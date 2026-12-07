// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

/// @notice The swap interface the fund trades through. The caller approves the router to pull
/// the input token first. In tests this is `MockSwapRouter`; in production it would be an
/// adapter in front of a DEX aggregator.
interface ISwapRouter {
  /// Pull `usdcIn` USDC from the caller and send it at least `minAssetOut` of `asset`.
  function swapUsdcForAsset(address asset, uint256 usdcIn, uint256 minAssetOut) external returns (uint256 assetOut);

  /// Pull `assetIn` of `asset` from the caller and send it at least `minUsdcOut` USDC.
  function swapAssetForUsdc(address asset, uint256 assetIn, uint256 minUsdcOut) external returns (uint256 usdcOut);
}
