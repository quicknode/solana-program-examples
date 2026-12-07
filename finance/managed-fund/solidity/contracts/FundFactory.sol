// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {IERC20Metadata} from "@openzeppelin/contracts/token/ERC20/extensions/IERC20Metadata.sol";

import {AssetRegistry} from "./AssetRegistry.sol";
import {ISwapRouter} from "./ISwapRouter.sol";
import {ManagedFund} from "./ManagedFund.sol";

/// @title FundFactory
/// @notice Deploys one `ManagedFund` contract per fund, at a caller-chosen index. The fund is
/// deployed with CREATE2, salted with its index, and the factory records which fund holds each
/// index, so an index can be used once.
contract FundFactory {
  mapping(uint256 index => ManagedFund) public fundAt;

  event FundCreated(uint256 indexed index, address indexed fund, address indexed manager);

  error IndexTaken();

  /// @notice Create a fund. The caller becomes its manager. The fee, slippage tolerance and
  /// rebalance threshold are fixed for the fund's life.
  function createFund(
    uint256 index,
    AssetRegistry registry,
    IERC20Metadata usdc,
    ISwapRouter swapRouter,
    uint16 feeBps,
    uint16 maxSlippageBps,
    uint16 rebalanceThresholdBps
  ) external returns (ManagedFund fund) {
    if (address(fundAt[index]) != address(0)) revert IndexTaken();
    fund = new ManagedFund{salt: bytes32(index)}(
      index,
      msg.sender,
      registry,
      usdc,
      swapRouter,
      feeBps,
      maxSlippageBps,
      rebalanceThresholdBps
    );
    fundAt[index] = fund;
    emit FundCreated(index, address(fund), msg.sender);
  }
}
