// This file is part of Rundler.
//
// Rundler is free software: you can redistribute it and/or modify it under the
// terms of the GNU Lesser General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later version.
//
// Rundler is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
// without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along with Rundler.
// If not, see https://www.gnu.org/licenses/.

//! The Maroo kernel authenticates the root EP runtime. A proxy or a delegatecall
//! cannot open the UserOp session, so each gas probe is a separate trace.

use alloy_primitives::{Address, B256, Bytes, U256};
use alloy_sol_types::{SolCall, SolError, SolEvent, SolValue};
use anyhow::{Context, ensure};
use rundler_contracts::{
    v0_6::{IEntryPoint::simulateHandleOpCall as LegacyCall, UserOperation as LegacyOp},
    v0_7::{
        IEntryPoint::{PostOpRevertReason, UserOperationEvent, UserOperationRevertReason},
        IEntryPointSimulations::simulateHandleOpCall,
        PostOpReverted,
    },
};
use rundler_provider::{
    EvmProvider, GethDebugTracerCallConfig, GethDebugTracerCallFrame as Frame,
    GethDebugTracingCallOptions, GethDebugTracingOptions, GethTrace, SimulationProvider,
    StateOverride, TransactionBuilder, TransactionRequest,
};
use rundler_types::{
    EntryPointVersion, UserOperation, UserOperationVariant, ValidationRevert, chain::ChainSpec,
    constants::SIMULATION_SENDER,
};
use rundler_utils::authorization_utils;

use super::{CALL_GAS_BUFFER_VALUE, GasEstimationError, MIN_CALL_GAS_LIMIT, Settings};

enum Outcome {
    Success(u128),
    Revert(Bytes),
}

impl Outcome {
    fn into_result(self) -> Result<u128, GasEstimationError> {
        match self {
            Self::Success(gas) => Ok(gas),
            Self::Revert(data) => Err(GasEstimationError::call_revert(data)),
        }
    }
}

pub(super) struct Simulation<'a, P> {
    provider: &'a P,
    block: B256,
    settings: Settings,
    overrides: StateOverride,
}

impl<'a, P: EvmProvider> Simulation<'a, P> {
    pub(super) fn for_op(
        provider: &'a P,
        block: B256,
        settings: Settings,
        chain: &ChainSpec,
        entry_point: &impl SimulationProvider,
        op: &impl UserOperation,
        overrides: &StateOverride,
    ) -> Option<Self> {
        if !chain.uses_maroo_pcl(op.entry_point_version()) {
            return None;
        }
        let mut overrides = overrides.clone();
        // v0.6 exposes simulateHandleOp on the deployed EntryPoint itself.
        overrides.entry(op.entry_point()).or_default().code = (op.entry_point_version()
            != EntryPointVersion::V0_6)
            .then(|| entry_point.get_simulations_bytecode().clone());
        if let Some(auth) = op.authorization_tuple() {
            authorization_utils::apply_7702_overrides(&mut overrides, op.sender(), auth.address);
        }
        Some(Self {
            provider,
            block,
            settings,
            overrides,
        })
    }

    pub(super) async fn estimate<E: SimulationProvider>(
        &self,
        op: UserOperationVariant,
        supplied_limit: Option<u128>,
    ) -> Result<u128, GasEstimationError> {
        // Check supplied limits once, when all other gas fields are known.
        if let Some(limit) = supplied_limit.filter(|&gas| gas != 0) {
            return Ok(limit);
        }
        // The EP skips the sender CALL entirely for empty calldata.
        if op.call_data().is_empty() {
            return Ok(MIN_CALL_GAS_LIMIT);
        }
        let max_rounds = self.settings.max_gas_estimation_rounds;
        let mut rounds = 0..max_rounds;
        let mut probe = async |gas| {
            if rounds.next().is_none() {
                return Err(anyhow::anyhow!(
                    "gas estimation failed to converge after {max_rounds} rounds"
                )
                .into());
            }
            self.trace::<E>(&op, Some(gas)).await
        };
        // Leave room for the B-1 guard. The node may silently cap the trace
        // below our requested gas, so retry only an initial EP AA95.
        let trace_limit = u128::from(self.settings.max_gas_estimation_gas)
            .saturating_sub(op.required_pre_execution_buffer())
            .saturating_sub(op.paymaster_post_op_gas_limit());
        let mut high =
            trace_limit.clamp(MIN_CALL_GAS_LIMIT, self.settings.max_bundle_execution_gas);
        let used = loop {
            match probe(high).await {
                Err(GasEstimationError::RevertInValidation(ValidationRevert::EntryPoint(
                    reason,
                ))) if reason == "AA95 out of gas" && high > MIN_CALL_GAS_LIMIT => {
                    high = (high / 2).max(MIN_CALL_GAS_LIMIT);
                }
                result => break result?.into_result()?,
            }
        };
        let max_success = high;
        let mut low = used
            .saturating_add(CALL_GAS_BUFFER_VALUE)
            .clamp(MIN_CALL_GAS_LIMIT, high);
        if low == high || matches!(probe(low).await?, Outcome::Success(_)) {
            return Ok(low);
        }
        // Nested calls may need more gas than they consume (EIP-150).
        // Double the lower bound until the midpoint is closer.
        while high - low > 1
            && (high - low).saturating_mul(100).div_ceil(high)
                > self.settings.call_gas_allowed_error_pct
        {
            let mid = (low * 2).min(low + (high - low) / 2);
            match probe(mid).await? {
                Outcome::Success(_) => high = mid,
                Outcome::Revert(_) => low = mid,
            }
        }
        Ok((high + CALL_GAS_BUFFER_VALUE).min(max_success))
    }

    // Check the exact returned limits, including PVG, fees and paymaster postOp.
    pub(super) async fn verify<E: SimulationProvider>(
        &self,
        op: UserOperationVariant,
    ) -> Result<(), GasEstimationError> {
        self.trace::<E>(&op, None).await?.into_result().map(|_| ())
    }

    async fn trace<E: SimulationProvider>(
        &self,
        op: &UserOperationVariant,
        guess: Option<u128>,
    ) -> Result<Outcome, GasEstimationError> {
        let tx = TransactionRequest::default()
            .with_from(SIMULATION_SENDER)
            .with_to(op.entry_point())
            .with_input(calldata(op, guess))
            .with_gas_limit(self.settings.max_gas_estimation_gas);
        let opts = GethDebugTracingCallOptions {
            tracing_options: GethDebugTracingOptions::call_tracer(
                GethDebugTracerCallConfig::default().with_log(),
            ),
            state_overrides: Some(self.overrides.clone()),
            ..Default::default()
        };
        let GethTrace::CallTracer(root) = self
            .provider
            .debug_trace_call(tx, Some(self.block.into()), opts)
            .await?
        else {
            return Err(
                anyhow::anyhow!("expected callTracer result for Maroo simulateHandleOp").into(),
            );
        };
        if root.error.is_some() {
            E::decode_simulate_handle_ops_revert(&root.output.clone().unwrap_or_default())?
                .map_err(GasEstimationError::RevertInValidation)?;
        } else if op.entry_point_version() == EntryPointVersion::V0_6 {
            return Err(anyhow::anyhow!("expected v0.6 ExecutionResult revert").into());
        }
        outcome(&root, op, guess.is_some()).map_err(Into::into)
    }
}

// Keep the user's actual calldata and signature for executeUserOp expansion.
// As in the proxy estimator, speculative upper bounds must not require funding.
fn calldata(op: &UserOperationVariant, guess: Option<u128>) -> Bytes {
    match op {
        UserOperationVariant::V0_6(op) => {
            let mut op = LegacyOp::from(op.clone());
            if let Some(gas) = guess {
                op.callGasLimit = U256::from(gas);
                op.maxFeePerGas = U256::ZERO;
            }
            LegacyCall {
                op,
                target: Address::ZERO,
                targetCallData: Bytes::new(),
            }
            .abi_encode()
            .into()
        }
        UserOperationVariant::V0_7(op) => {
            let mut op = op.packed().clone();
            if let Some(gas) = guess {
                op.accountGasLimits[16..].copy_from_slice(&gas.to_be_bytes());
                op.gasFees[16..].fill(0);
            }
            simulateHandleOpCall {
                op,
                target: Address::ZERO,
                targetCallData: Bytes::new(),
            }
            .abi_encode()
            .into()
        }
    }
}

fn outcome(root: &Frame, op: &UserOperationVariant, probing: bool) -> anyhow::Result<Outcome> {
    let ep = op.entry_point();
    ensure!(root.to == Some(ep), "unexpected Maroo trace destination");
    let inner = root
        .calls
        .iter()
        .find(|c| c.is_call() && c.from == ep && c.to == Some(ep))
        .context("missing Maroo innerHandleOp")?;
    // executeUserOpWithPcl(address,bytes,uint256) on all three EntryPoints.
    let wrapper = inner.calls.iter().find(|c| {
        c.is_call()
            && c.from == ep
            && c.to == Some(ep)
            && c.input.starts_with(&[0x8d, 0x3e, 0xed, 0xc5])
    });
    ensure!(
        wrapper.is_none() == op.call_data().is_empty(),
        "unexpected Maroo PCL wrapper presence"
    );
    if let Some(call) = wrapper
        && call.error.is_some()
    {
        return Ok(Outcome::Revert(call.output.clone().unwrap_or_default()));
    }

    let wrapper_result = |call: &Frame| {
        <(bool, Bytes)>::abi_decode_params(
            call.output
                .as_deref()
                .context("missing Maroo wrapper output")?,
        )
        .map_err(anyhow::Error::from)
    };
    // v0.6 deliberately reverts with ExecutionResult. Geth discards the logs
    // in this case, but keeps the wrapper's (success, result) return data.
    if op.entry_point_version() == EntryPointVersion::V0_6 {
        if inner.error.is_some() {
            return Ok(Outcome::Revert(inner.output.clone().unwrap_or_default()));
        }
        let Some(wrapper) = wrapper else {
            return Ok(Outcome::Success(0));
        };
        let (success, reason) = wrapper_result(wrapper)?;
        if !success {
            return Ok(Outcome::Revert(reason));
        }
    } else {
        // The outer call can succeed even when validation was followed by a
        // reverted user call or postOp. Only trust logs emitted by the EP.
        let mut success = None;
        let mut reason = Bytes::new();
        let mut post_op_reverted = false;
        for log in root
            .logs
            .iter()
            .chain(&inner.logs)
            .filter(|log| log.address == Some(ep))
        {
            let topics = log.topics.as_deref().unwrap_or_default();
            let data: &[u8] = log.data.as_ref().map(AsRef::as_ref).unwrap_or_default();
            match topics.first() {
                Some(&UserOperationEvent::SIGNATURE_HASH) => {
                    let event = UserOperationEvent::decode_raw_log(topics.iter().copied(), data)?;
                    ensure!(
                        event.sender == op.sender()
                            && event.nonce == op.nonce()
                            && success.is_none(),
                        "unexpected Maroo UserOperationEvent"
                    );
                    success = Some(event.success);
                }
                Some(&UserOperationRevertReason::SIGNATURE_HASH) => {
                    reason =
                        UserOperationRevertReason::decode_raw_log(topics.iter().copied(), data)?
                            .revertReason;
                }
                Some(&PostOpRevertReason::SIGNATURE_HASH) => {
                    let event = PostOpRevertReason::decode_raw_log(topics.iter().copied(), data)?;
                    reason = event.revertReason;
                    post_op_reverted = event.sender == op.sender()
                        && event.nonce == op.nonce()
                        && reason.starts_with(&PostOpReverted::SELECTOR);
                }
                _ => {}
            }
        }
        if !success.context("missing Maroo UserOperationEvent; callTracer withLog is required")? {
            // A zero-fee probe can fail in postOp after the sender succeeded.
            // Only use that measurement with explicit wrapper success. The
            // final trace must pass postOp with the requested fees.
            if !probing || !post_op_reverted || op.paymaster().is_none() {
                return Ok(Outcome::Revert(reason));
            }
            let (ok, result) = wrapper_result(wrapper.context("missing Maroo wrapper")?)?;
            if !ok {
                return Ok(Outcome::Revert(result));
            }
        }
    }
    let Some(wrapper) = wrapper else {
        return Ok(Outcome::Success(0));
    };
    let sender = wrapper
        .calls
        .iter()
        .find(|c| c.is_call() && c.from == ep && c.to == Some(op.sender()))
        .context("missing Maroo account execution")?;
    ensure!(sender.error.is_none(), "inconsistent Maroo account outcome");
    Ok(Outcome::Success(sender.gas_used.try_into()?))
}

#[cfg(test)]
pub(super) fn successful_trace(ep: Address, sender: Address) -> Frame {
    use alloy_primitives::bytes;
    use serde_json::json;

    let mut root = Frame {
        to: Some(ep),
        ..Default::default()
    };
    let mut inner = Frame {
        typ: "CALL".into(),
        from: ep,
        to: Some(ep),
        ..Default::default()
    };
    let mut wrapper = inner.clone();
    wrapper.input = bytes!("8d3eedc5");
    wrapper.calls.push(Frame {
        typ: "CALL".into(),
        from: ep,
        to: Some(sender),
        gas_used: U256::from(22_138),
        ..Default::default()
    });
    inner.calls.push(wrapper);
    root.calls.push(inner);
    let event = UserOperationEvent {
        sender,
        nonce: U256::ZERO,
        success: true,
        ..Default::default()
    }
    .encode_log_data();
    root.calls[0].logs.push(
        serde_json::from_value(json!({
            "address": ep, "topics":event.topics(), "data":event.data
        }))
        .unwrap(),
    );
    root
}

#[cfg(test)]
mod tests {
    use alloy_primitives::bytes;
    use rundler_contracts::v0_7::PackedUserOperation;
    use rundler_types::v0_7::UserOperationBuilder;
    use serde_json::json;

    use super::*;

    #[test]
    fn packed_trace_requires_matching_entry_point_event() {
        let chain = ChainSpec {
            maroo_pcl_enabled: true,
            ..Default::default()
        };
        let op: UserOperationVariant = UserOperationBuilder::from_packed(
            PackedUserOperation {
                sender: Address::repeat_byte(1),
                callData: bytes!("01"),
                ..Default::default()
            },
            &chain,
            EntryPointVersion::V0_9,
            None,
        )
        .unwrap()
        .paymaster(Address::repeat_byte(2), 100_000, 50_000, Bytes::new())
        .try_build()
        .unwrap()
        .into();
        let ep = op.entry_point();
        let mut root = successful_trace(ep, op.sender());
        assert_eq!(
            outcome(&root, &op, false).unwrap().into_result().unwrap(),
            22_138
        );
        root.calls[0].logs.clear();
        assert!(outcome(&root, &op, false).is_err());

        let event = |address: Address, nonce: U256, success: bool| {
            let log = UserOperationEvent {
                sender: op.sender(),
                nonce,
                success,
                ..Default::default()
            }
            .encode_log_data();
            serde_json::from_value(
                json!({"address": address, "topics":log.topics(), "data":log.data}),
            )
            .unwrap()
        };
        root.calls[0].logs = vec![event(op.sender(), op.nonce(), true)];
        assert!(outcome(&root, &op, false).is_err());
        root.calls[0].logs = vec![event(ep, U256::ONE, true)];
        assert!(outcome(&root, &op, false).is_err());

        // A failed postOp can leave a successful account CALL in the trace.
        root.calls[0].logs.clear();
        root.logs.push(event(ep, op.nonce(), false));
        let revert: Bytes = PostOpReverted {
            returnData: bytes!("deadbeef"),
        }
        .abi_encode()
        .into();
        let reason = PostOpRevertReason {
            sender: op.sender(),
            revertReason: revert.clone(),
            ..Default::default()
        }
        .encode_log_data();
        root.logs.push(
            serde_json::from_value(
                json!({"address":ep,"topics":reason.topics(),"data":reason.data}),
            )
            .unwrap(),
        );
        assert!(outcome(&root, &op, true).is_err());
        root.calls[0].calls[0].output = Some((true, Bytes::new()).abi_encode_params().into());
        assert!(matches!(
            outcome(&root, &op, true),
            Ok(Outcome::Success(22_138))
        ));
        assert!(matches!(outcome(&root, &op, false), Ok(Outcome::Revert(data)) if data == revert));

        // A failing postOp must not hide a failed sender or PCL call.
        root.calls[0].calls[0].output = Some((false, bytes!("abcd")).abi_encode_params().into());
        assert!(
            matches!(outcome(&root, &op, true), Ok(Outcome::Revert(data)) if data == bytes!("abcd"))
        );
        root.calls[0].calls[0].error = Some("execution reverted".into());
        root.calls[0].calls[0].output = Some(bytes!("cafe"));
        assert!(
            matches!(outcome(&root, &op, true), Ok(Outcome::Revert(data)) if data == bytes!("cafe"))
        );
    }
}
