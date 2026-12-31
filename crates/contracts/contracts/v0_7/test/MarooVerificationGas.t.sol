// SPDX-License-Identifier: UNLICENSED
pragma solidity ^0.8.26;

import {VerificationGasEstimationHelper as Helper} from "../src/VerificationGasEstimationHelper.sol";
import {IEntryPointSimulations} from "@account-abstraction/interfaces/IEntryPointSimulations.sol";
import {PackedUserOperation} from "@account-abstraction/interfaces/PackedUserOperation.sol";
import {UserOperationLib} from "@account-abstraction/core/UserOperationLib.sol";
import {EstimateGasResult} from "common/interfaces/EstimationTypes.sol";

contract MarooVerificationGasTest {
    using UserOperationLib for PackedUserOperation;
    uint256 private constant FEE = 1e12;
    uint256 private constant ERROR_PCT = 10;
    uint256 private constant ACCOUNT_MIN = 75_000;
    uint256 private constant PAYMASTER_MIN = 45_000;
    bool private maroo;

    function simulateValidation(PackedUserOperation calldata op)
        external view returns (IEntryPointSimulations.ValidationResult memory result)
    {
        require(op.unpackVerificationGasLimit() >= ACCOUNT_MIN);
        require(op.unpackPaymasterVerificationGasLimit() >= PAYMASTER_MIN);
        uint256 gas = op.unpackVerificationGasLimit() + op.unpackCallGasLimit()
            + op.unpackPaymasterVerificationGasLimit() + op.unpackPostOpGasLimit() + op.preVerificationGas;
        if (maroo) {
            require(op.unpackPostOpGasLimit() == 80_000);
            if (op.callData.length != 0) gas += 321_687;
        }
        require(op.unpackMaxFeePerGas() == (FEE + gas - 1) / gas);
        require(op.unpackMaxPriorityFeePerGas() == op.unpackMaxFeePerGas());
        result.returnInfo.prefund = gas * op.unpackMaxFeePerGas();
    }

    function testMarooBothSearches() public {
        maroo = true;
        _estimate(hex"12345678", 321_687);
        _estimate("", 0);
    }

    function testStandardBothSearches() public {
        _estimate(hex"12345678", 0);
    }

    function _estimate(bytes memory data, uint256 overhead) private {
        Helper helper = new Helper();
        PackedUserOperation memory op;
        op.callData = data;
        op.accountGasLimits = bytes32(uint256(500_000) << 128 | 100_000);
        op.paymasterAndData = abi.encodePacked(address(this), uint128(200_000), uint128(80_000));
        Helper.EstimateGasArgs memory args = Helper.EstimateGasArgs(
            IEntryPointSimulations(address(this)), op, 0, 5_000_000, ERROR_PCT, false, FEE, overhead, maroo
        );
        try helper.estimateVerificationGas(args) {
            revert("expected account search result");
        } catch (bytes memory result) {
            this.checkEstimate(result, ACCOUNT_MIN);
        }
        try helper.estimatePaymasterVerificationGas(args) {
            revert("expected paymaster search result");
        } catch (bytes memory result) {
            this.checkEstimate(result, PAYMASTER_MIN);
        }
    }

    function checkEstimate(bytes calldata result, uint256 minimum) external pure {
        require(bytes4(result) == EstimateGasResult.selector);
        (uint256 estimate,) = abi.decode(result[4:], (uint256, uint256));
        // BinarySearchLib measures the error relative to the lowest successful guess.
        require(estimate >= minimum && (estimate - minimum) * 100 <= estimate * ERROR_PCT);
    }
}
