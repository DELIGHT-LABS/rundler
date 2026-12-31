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

//! Utilities for 7702 authorization tuples

use alloy_primitives::{Address, FixedBytes, fixed_bytes};
use alloy_rpc_types_eth::state::StateOverride;

/// Apply a [7702](https://github.com/ethereum/EIPs/blob/master/EIPS/eip-7702.md)
/// overrides to `StateOverride`.
pub fn apply_7702_overrides(
    state_override: &mut StateOverride,
    sender: Address,
    eip7702_auth_address: Address,
) {
    // A balance or storage override must not suppress delegation. Respect
    // explicit code, including an explicit empty code override.
    state_override
        .entry(sender)
        .or_default()
        .code
        .get_or_insert_with(|| {
            let prefix: FixedBytes<3> = fixed_bytes!("ef0100");
            let code: FixedBytes<23> = prefix.concat_const(eip7702_auth_address.into());
            code.into()
        });
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, U256};

    use super::*;

    #[test]
    fn delegation_preserves_balance_and_explicit_code() {
        let sender = Address::repeat_byte(1);
        let delegate = Address::repeat_byte(2);
        let mut state = StateOverride::default();
        state.entry(sender).or_default().balance = Some(U256::ONE);
        apply_7702_overrides(&mut state, sender, delegate);
        assert_eq!(state[&sender].balance, Some(U256::ONE));
        let code = state[&sender].code.as_ref().unwrap();
        assert_eq!(&code[..3], &[0xef, 0x01, 0x00]);
        assert_eq!(&code[3..], delegate.as_slice());

        state.get_mut(&sender).unwrap().code = Some(Bytes::new());
        apply_7702_overrides(&mut state, sender, delegate);
        assert_eq!(state[&sender].code, Some(Bytes::new()));
    }
}
