// SPDX-License-Identifier: GPL-3.0
pragma solidity ^0.8.28;

import {MarooEntryPointSimulations} from "rundler/MarooEntryPointSimulations.sol";
import {MarooSimulationBase} from "maroo/MarooSimulationBase.sol";
import {PackedUserOperation} from "@account-abstraction/interfaces/PackedUserOperation.sol";
import {IEntryPoint} from "@account-abstraction/interfaces/IEntryPoint.sol";
import {IAccountExecute} from "@account-abstraction/interfaces/IAccountExecute.sol";

interface Vm {
    function prank(address caller, address origin) external;
    function expectRevert(bytes calldata data) external;
    function getDeployedCode(string calldata artifact) external view returns (bytes memory);
    function etch(address target, bytes calldata code) external;
}

abstract contract SimulationTest {
    Vm private constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    MarooEntryPointSimulations private constant ep = MarooEntryPointSimulations(payable(address(0x4337)));
    uint256 private maxCost;
    bool private executed;
    uint256 private contextLength;
    uint256 private missingFunds;
    bool private fundAccount;

    function setUp() public {
        bytes memory code = vm.getDeployedCode("MarooEntryPointSimulations.sol:MarooEntryPointSimulations");
        require(code.length <= 24576);
        vm.etch(address(ep), code);
    }

    function _op() private view returns (PackedUserOperation memory op) {
        op.sender = address(this);
        op.accountGasLimits = bytes32((uint256(500_000) << 128) | 100_000);
        op.preVerificationGas = 50_000;
        op.gasFees = bytes32((uint256(3) << 128) | 3);
        op.callData = abi.encodeCall(this.execute, ());
    }

    function validateUserOp(PackedUserOperation calldata, bytes32, uint256 missing) external returns (uint256) {
        missingFunds = missing;
        if (fundAccount) ep.depositTo{value: missing}(address(this));
        return 0;
    }

    function validatePaymasterUserOp(PackedUserOperation calldata, bytes32, uint256 cost)
        external
        returns (bytes memory, uint256)
    {
        maxCost = cost;
        return (new bytes(contextLength), 0);
    }

    function execute() external {
        require(msg.sender == address(ep));
        executed = true;
    }

    function testEmptyAndNonEmptyPrefund() public {
        PackedUserOperation memory op = _op();
        uint256 base = 650_000 * 3;
        ep.depositTo{value: base}(address(this));
        vm.expectRevert(abi.encodeWithSelector(IEntryPoint.FailedOp.selector, 0, "AA21 didn't pay prefund"));
        ep.simulateValidation(op);
        op.callData = "";
        require(ep.simulateValidation(op).returnInfo.prefund == base);
    }

    function testMissingAccountFunds() public {
        PackedUserOperation memory op = _op();
        ep.depositTo{value: 650_000 * 3}(address(this));
        fundAccount = true;
        ep.simulateValidation(op);
        require(missingFunds == (320_064 + uint256(100_000) / 63 + 9 * 4) * 3);
    }

    function _contextOp(uint256 size) private returns (PackedUserOperation memory op) {
        op = _op();
        op.callData = "";
        op.paymasterAndData = abi.encodePacked(address(this), uint128(200_000), uint128(80_000));
        ep.depositTo{value: 3_000_000}(address(this));
        contextLength = size;
    }

    function _checkPaymasterGasLimit(string memory reason) internal {
        // The paymaster call succeeds, but encoding the full op exceeds its gas allowance.
        PackedUserOperation memory op = _contextOp(0);
        maxCost = 1;
        op.signature = new bytes(65_536);
        op.paymasterAndData = abi.encodePacked(address(this), uint128(5_000), uint128(80_000));
        vm.expectRevert(abi.encodeWithSelector(IEntryPoint.FailedOp.selector, 0, reason));
        ep.simulateValidation(op);
    }

    function testLargeExecuteUserOpPrefund() public {
        PackedUserOperation memory op = _op();
        op.callData = abi.encodePacked(IAccountExecute.executeUserOp.selector, new bytes(129_024 - 4));
        op.signature = new bytes(65);
        uint256 len = abi.encodeCall(IAccountExecute.executeUserOp, (op, bytes32(0))).length;
        require(len == 129_604);
        uint256 words = (len + 31) / 32 + 16;
        uint256 extra = 320_064 + uint256(100_000) / 63 + 9 * len + 4 * (words * words / 512);
        uint256 required = (650_000 + extra) * 3;
        ep.depositTo{value: required}(address(this));
        require(ep.simulateValidation(op).returnInfo.prefund == required);
    }

    function testMaxContext() public {
        PackedUserOperation memory op = _contextOp(2048);
        require(ep.simulateValidation(op).returnInfo.paymasterContext.length == 2048);
    }

    function _checkOversizedContext(string memory reason) internal {
        PackedUserOperation memory op = _contextOp(2049);
        bytes memory result = abi.encode(new bytes(2049), uint256(0));
        assembly ("memory-safe") {
            mstore(result, 2048)
        }
        vm.expectRevert(abi.encodeWithSelector(IEntryPoint.FailedOpWithRevert.selector, 0, reason, result));
        ep.simulateValidation(op);
    }

    function testPaymasterExecuteUserOp() public {
        PackedUserOperation memory op = _op();
        op.callData = hex"8dd7712f";
        op.signature = new bytes(65);
        op.paymasterAndData = abi.encodePacked(address(this), uint128(200_000), uint128(80_000));
        uint256 len = abi.encodeCall(IAccountExecute.executeUserOp, (op, bytes32(0))).length;
        require(len == 484 + 32 + 96 + 64);
        uint256 words = (len + 31) / 32 + 16;
        uint256 base = 930_000 * 3;
        uint256 extra = (320_064 + uint256(100_000) / 63 + 9 * len + 4 * (words * words / 512)) * 3;
        ep.depositTo{value: base}(address(this));
        vm.expectRevert(abi.encodeWithSelector(IEntryPoint.FailedOp.selector, 0, "AA31 paymaster deposit too low"));
        ep.simulateValidation(op);
        ep.depositTo{value: extra}(address(this));
        require(ep.simulateValidation(op).returnInfo.prefund == base + extra);
        require(maxCost == base + extra);
    }

    function testBundleRequiresRealEntryPoint() public {
        PackedUserOperation[] memory ops = new PackedUserOperation[](1);
        ops[0] = _op();
        ep.depositTo{value: 3_000_000}(address(this));
        vm.expectRevert(abi.encodeWithSelector(MarooSimulationBase.BundleRequiresRealEntryPoint.selector));
        vm.prank(address(0x1234), address(0x1234));
        ep.handleOps(ops, payable(address(0x1234)));
    }

    function testSimulateHandleOp() public {
        _checkExecution(false);
    }

    function testSimulateHandleOpNoPostOp() public {
        _checkExecution(true);
    }

    function _checkExecution(bool skipPostOp) private {
        PackedUserOperation memory op = _op();
        ep.depositTo{value: 3_000_000}(address(this));
        // No PCL precompile is installed. A wrapper would fail before execute().
        vm.prank(address(0x1234), address(0x1234));
        if (skipPostOp) {
            ep.simulateHandleOpNoPostOp(op, address(0), "");
        } else {
            ep.simulateHandleOp(op, address(0), "");
        }
        require(executed);
    }
}
