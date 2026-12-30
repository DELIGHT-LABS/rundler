// SPDX-License-Identifier: GPL-3.0
pragma solidity ^0.8.28;

// Compiled separately against each version's simulation contract.
import {EntryPointSimulations} from "rundler/EntryPointSimulations.sol";
import {PackedUserOperation} from "@account-abstraction/interfaces/PackedUserOperation.sol";
import {IAccountExecute} from "@account-abstraction/interfaces/IAccountExecute.sol";

import {IPaymaster} from "@account-abstraction/interfaces/IPaymaster.sol";
import {Exec} from "@account-abstraction/utils/Exec.sol";
import {finalizeAllocation} from "@account-abstraction/core/Helpers.sol";

/// State override only. Keep upstream execution for simulateHandleOp and
/// simulateHandleOpNoPostOp: Maroo only authorizes PCL hooks under handleOps
/// and handleAggregatedOps. Actual policy execution is checked on the real EP.
abstract contract MarooSimulationBase is EntryPointSimulations {
    error BundleRequiresRealEntryPoint();

    // This hook is exclusive to bundle validation. Fail closed if this override
    // is accidentally used for a bundle: it cannot enforce PCL. This also keeps
    // the simulation runtime within the EIP-170 size limit.
    function _validateAccountAndPaymasterValidationData(uint256, uint256, uint256, address) internal pure override {
        revert BundleRequiresRealEntryPoint();
    }

    uint256 private constant MAX_CONTEXT = 2048;
    uint256 private constant MAX_REVERT_REASON = 2048;

    // v0.8 does not expose a virtual _callValidatePaymasterUserOp. Mirror the
    // pinned EP here so the return size is checked before copying the context
    // and before the AA36 gas check. The ABI head and length occupy 96 bytes.
    function _validatePaymasterPrepayment(uint256 opIndex, PackedUserOperation calldata op, UserOpInfo memory opInfo)
        internal
        override
        returns (bytes memory context, uint256 validationData)
    {
        uint256 preGas = gasleft();
        address paymaster = opInfo.mUserOp.paymaster;
        if (!_tryDecrementDeposit(paymaster, opInfo.prefund)) {
            revert FailedOp(opIndex, "AA31 paymaster deposit too low");
        }
        uint256 limit = opInfo.mUserOp.paymasterVerificationGasLimit;
        uint256 ptr = _getFreePtr();
        bytes memory data = abi.encodeCall(IPaymaster.validatePaymasterUserOp, (op, opInfo.userOpHash, opInfo.prefund));
        bool success;
        uint256 size;
        uint256 offset;
        uint256 length;
        assembly ("memory-safe") {
            success := call(limit, paymaster, 0, add(data, 32), mload(data), 0, 0)
            size := returndatasize()
            if and(success, and(iszero(lt(size, 96)), iszero(gt(size, add(96, MAX_CONTEXT))))) {
                returndatacopy(ptr, 0, size)
                offset := mload(ptr)
                validationData := mload(add(ptr, 32))
                context := add(ptr, 64)
                length := mload(context)
            }
        }
        if (!success) {
            revert FailedOpWithRevert(opIndex, "AA33 reverted", Exec.getReturnData(MAX_REVERT_REASON));
        }
        // An out-of-range response was not copied, leaving offset at zero.
        if (offset != 64 || length > MAX_CONTEXT || !_validContextSize(size, length)) {
            revert FailedOpWithRevert(opIndex, _contextError(), Exec.getReturnData(MAX_REVERT_REASON));
        }
        finalizeAllocation(ptr, size);
        if (preGas - gasleft() > limit) {
            revert FailedOp(opIndex, _paymasterGasError());
        }
    }

    function _paymasterGasError() internal pure virtual returns (string memory);
    function _contextError() internal pure virtual returns (string memory);
    function _validContextSize(uint256 size, uint256 length) internal pure virtual returns (bool);

    // Upstream _getRequiredPrefund only has MemoryUserOp, which lacks dynamic
    // fields. Apply the B-1 delta at the first hook with calldata, before any
    // deposit checks. The account uses the argument and the paymaster and
    // simulation result use opInfo.prefund. Leave the signed gas limits intact.
    function _validateAccountPrepayment(
        uint256 opIndex,
        PackedUserOperation calldata op,
        UserOpInfo memory opInfo,
        uint256 requiredPrefund
    ) internal override returns (uint256) {
        uint256 len = op.callData.length;
        if (len != 0) {
            unchecked {
                if (len >= 4 && bytes4(op.callData[:4]) == IAccountExecute.executeUserOp.selector) {
                    len = 484 + _pad32(op.initCode.length) + _pad32(len) + _pad32(op.paymasterAndData.length)
                        + _pad32(op.signature.length);
                }
                uint256 words = (len + 31) / 32 + 16;
                uint256 quad = words * words / 512;
                uint256 extraGas = opInfo.mUserOp.callGasLimit / 63 + 64 + 320_000 + 9 * len + 4 * quad;
                requiredPrefund += extraGas * opInfo.mUserOp.maxFeePerGas;
                opInfo.prefund = requiredPrefund;
            }
        }
        return super._validateAccountPrepayment(opIndex, op, opInfo, requiredPrefund);
    }

    function _pad32(uint256 len) internal pure returns (uint256) {
        unchecked {
            return (len + 31) & ~uint256(31);
        }
    }
}
