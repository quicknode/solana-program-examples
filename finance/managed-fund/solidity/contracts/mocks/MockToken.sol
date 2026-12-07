// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";

/// @notice Test-only ERC-20 with configurable decimals. Its owner, and one minter (the mock
/// swap router), may mint and burn freely.
contract MockToken is ERC20 {
  uint8 private immutable _decimals;
  address public immutable owner;
  address public minter;

  error NotAllowed();

  constructor(string memory name_, string memory symbol_, uint8 decimals_) ERC20(name_, symbol_) {
    _decimals = decimals_;
    owner = msg.sender;
  }

  function decimals() public view override returns (uint8) {
    return _decimals;
  }

  function setMinter(address minter_) external {
    if (msg.sender != owner) revert NotAllowed();
    minter = minter_;
  }

  function mint(address to, uint256 amount) external {
    if (msg.sender != owner && msg.sender != minter) revert NotAllowed();
    _mint(to, amount);
  }

  function burn(address from, uint256 amount) external {
    if (msg.sender != owner && msg.sender != minter) revert NotAllowed();
    _burn(from, amount);
  }
}
