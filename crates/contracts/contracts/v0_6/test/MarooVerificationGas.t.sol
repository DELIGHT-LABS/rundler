// SPDX-License-Identifier: UNLICENSED
pragma solidity ^0.8.26;

import {VerificationGasEstimationHelper as Helper} from "../src/VerificationGasEstimationHelper.sol";
import {IEntryPoint} from "@account-abstraction/interfaces/IEntryPoint.sol";
import {IStakeManager} from "@account-abstraction/interfaces/IStakeManager.sol";
import {UserOperation} from "@account-abstraction/interfaces/UserOperation.sol";
import {EstimateGasResult} from "common/interfaces/EstimationTypes.sol";

contract MarooVerificationGasTest {
    uint256 private constant FEE = 1e12;
    uint256 private constant ERROR_PCT = 10;
    uint256 private constant ACCOUNT_MIN = 75_000;
    bool private maroo;

    function simulateValidation(UserOperation calldata op) external view {
        require(op.verificationGasLimit >= ACCOUNT_MIN);
        uint256 gas = op.callGasLimit + op.preVerificationGas + op.verificationGasLimit;
        if (maroo) {
            gas += 2 * op.verificationGasLimit;
            if (op.callData.length != 0) gas += 321_687;
        }
        require(op.maxFeePerGas == (FEE + gas - 1) / gas);
        require(op.maxPriorityFeePerGas == op.maxFeePerGas);
        IEntryPoint.ReturnInfo memory info;
        IStakeManager.StakeInfo memory stake;
        revert IEntryPoint.ValidationResult(info, stake, stake, stake);
    }

    function testMarooWithPaymaster() public {
        maroo = true;
        _estimate(hex"12345678", 321_687);
        _estimate("", 0);
    }

    function testStandardWithPaymaster() public {
        _estimate(hex"12345678", 0);
    }

    function _estimate(bytes memory data, uint256 overhead) private {
        Helper helper = new Helper();
        UserOperation memory op;
        op.callData = data;
        op.callGasLimit = 100_000;
        op.paymasterAndData = abi.encodePacked(address(this));
        Helper.EstimateGasArgs memory args = Helper.EstimateGasArgs(
            IEntryPoint(address(this)), op, 0, 5_000_000, ERROR_PCT, false, FEE, overhead, maroo
        );
        try helper.estimateVerificationGas(args) {
            revert("expected search result");
        } catch (bytes memory result) {
            this.checkEstimate(result, ACCOUNT_MIN);
        }
    }

    function checkEstimate(bytes calldata result, uint256 minimum) external pure {
        require(bytes4(result) == EstimateGasResult.selector);
        (uint256 estimate,) = abi.decode(result[4:], (uint256, uint256));
        // BinarySearchLib measures the error relative to the lowest successful guess.
        require(estimate >= minimum && (estimate - minimum) * 100 <= estimate * ERROR_PCT);
    }
}
