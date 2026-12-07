// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {IERC20Metadata} from "@openzeppelin/contracts/token/ERC20/extensions/IERC20Metadata.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";

import {ISwapRouter} from "../ISwapRouter.sol";
import {MockToken} from "./MockToken.sol";

/// @notice Test-only stand-in for a DEX aggregator. It stores a USDC price per whole token for
/// each basket token, is the minter of every basket token, and mints or burns to simulate swaps.
/// USDC paid in is kept in the router's own balance, which also funds the USDC it pays out.
contract MockSwapRouter is ISwapRouter {
  using SafeERC20 for IERC20Metadata;

  IERC20Metadata public immutable usdc;
  address public immutable owner;

  /// USDC minor units per whole token, e.g. 250_000_000 means 1 TSLAx = $250.
  mapping(address token => uint256) public usdcPerToken;

  error NotOwner();
  error ZeroRate();
  error SlippageExceeded();

  constructor(IERC20Metadata usdc_) {
    usdc = usdc_;
    owner = msg.sender;
  }

  function setRate(address token, uint256 rate) external {
    if (msg.sender != owner) revert NotOwner();
    usdcPerToken[token] = rate;
  }

  function swapUsdcForAsset(address asset, uint256 usdcIn, uint256 minAssetOut) external returns (uint256 assetOut) {
    uint256 rate = usdcPerToken[asset];
    if (rate == 0) revert ZeroRate();
    assetOut = (usdcIn * 10 ** MockToken(asset).decimals()) / rate;
    if (assetOut < minAssetOut) revert SlippageExceeded();
    usdc.safeTransferFrom(msg.sender, address(this), usdcIn);
    MockToken(asset).mint(msg.sender, assetOut);
  }

  function swapAssetForUsdc(address asset, uint256 assetIn, uint256 minUsdcOut) external returns (uint256 usdcOut) {
    uint256 rate = usdcPerToken[asset];
    if (rate == 0) revert ZeroRate();
    usdcOut = (assetIn * rate) / 10 ** MockToken(asset).decimals();
    if (usdcOut < minUsdcOut) revert SlippageExceeded();
    IERC20Metadata(asset).safeTransferFrom(msg.sender, address(this), assetIn);
    MockToken(asset).burn(address(this), assetIn);
    usdc.safeTransfer(msg.sender, usdcOut);
  }
}
