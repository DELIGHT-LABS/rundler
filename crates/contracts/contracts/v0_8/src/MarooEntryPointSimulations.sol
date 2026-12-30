// SPDX-License-Identifier: GPL-3.0
pragma solidity ^0.8.28;

import {MarooSimulationBase} from "maroo/MarooSimulationBase.sol";

contract MarooEntryPointSimulations is MarooSimulationBase {
    function _paymasterGasError() internal pure override returns (string memory) {
        return "AA36 over paymasterVerificationGasLimit";
    }

    function _contextError() internal pure override returns (string memory) {
        return "AA33 reverted";
    }

    function _validContextSize(uint256 size, uint256 length) internal pure override returns (bool) {
        return length + 31 >= size - 96;
    }
}
