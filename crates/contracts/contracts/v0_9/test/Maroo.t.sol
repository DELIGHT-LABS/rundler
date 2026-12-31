// SPDX-License-Identifier: GPL-3.0
pragma solidity ^0.8.28;

import {SimulationTest} from "maroo/test/Simulation.t.sol";

contract MarooTest is SimulationTest("v0_9") {
    function testPaymasterGasLimit() public {
        _checkPaymasterGasLimit("AA36 over pmVerificationGasLimit");
    }

    function testOversizedContext() public {
        _checkOversizedContext("AA35 malformed paymaster data");
    }
}
