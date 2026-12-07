// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";

/// @title Valuation
/// @notice Converts between token amounts and USDC amounts at a Pyth price. A whole token is
/// worth `price * 10^expo` dollars, a token has `assetDecimals` decimals and USDC has
/// `usdcDecimals`, so the value of `amount` minor units in USDC minor units is
/// `amount * price * 10^(usdcDecimals + expo - assetDecimals)`. Pyth's US equity feeds use an
/// exponent of -5 and its crypto feeds -8, so the exponent is read from each price rather than
/// assumed. Every function multiplies before it divides. Solidity reverts on overflow, so no
/// result is ever silently wrapped.
library Valuation {
  /// `numerator * 10^power / denominator` as a fraction, for a power of either sign: a negative
  /// power multiplies the denominator by `10^-power` instead.
  function _fraction(uint256 numerator, int256 power, uint256 denominator) private pure returns (uint256, uint256) {
    if (power >= 0) return (numerator * 10 ** uint256(power), denominator);
    return (numerator, denominator * 10 ** uint256(-power));
  }

  function _mulPow10Div(uint256 numerator, int256 power, uint256 denominator) private pure returns (uint256) {
    (uint256 n, uint256 d) = _fraction(numerator, power, denominator);
    return n / d;
  }

  function _mulPow10DivCeil(uint256 numerator, int256 power, uint256 denominator) private pure returns (uint256) {
    (uint256 n, uint256 d) = _fraction(numerator, power, denominator);
    return Math.ceilDiv(n, d);
  }

  /// Value of `amount` token minor units in USDC minor units, rounded down.
  function assetValueInUsdc(
    uint256 amount,
    uint256 price,
    int32 expo,
    uint8 assetDecimals,
    uint8 usdcDecimals
  ) internal pure returns (uint256) {
    int256 power = int256(uint256(usdcDecimals)) + expo - int256(uint256(assetDecimals));
    return _mulPow10Div(amount * price, power, 1);
  }

  /// `assetValueInUsdc` rounded up. `deposit` prices new shares against NAV, and a NAV rounded
  /// down per asset is understated, which would mint the depositor more shares than their USDC
  /// buys at the expense of existing holders. Rounding each asset up overstates NAV by under one
  /// minor unit per asset instead, so the share count, rounded down, goes against the depositor.
  function assetValueInUsdcRoundedUp(
    uint256 amount,
    uint256 price,
    int32 expo,
    uint8 assetDecimals,
    uint8 usdcDecimals
  ) internal pure returns (uint256) {
    int256 power = int256(uint256(usdcDecimals)) + expo - int256(uint256(assetDecimals));
    return _mulPow10DivCeil(amount * price, power, 1);
  }

  /// `shareBps` of the value of `amount` token minor units, in USDC minor units, rounded up in a
  /// single division. `rebalance` sets its sell leg's minimum output to this. Rounding the value
  /// down and then the share down again would let the floor sit up to a minor unit below the
  /// exact figure and accept a sale paying less than the tolerance allows.
  function assetValueShareInUsdcRoundedUp(
    uint256 amount,
    uint256 price,
    int32 expo,
    uint8 assetDecimals,
    uint8 usdcDecimals,
    uint256 shareBps
  ) internal pure returns (uint256) {
    int256 power = int256(uint256(usdcDecimals)) + expo - int256(uint256(assetDecimals));
    return _mulPow10DivCeil(amount * price * shareBps, power, 10_000);
  }

  /// How many token minor units `usdcAmount` USDC minor units buys at the price, rounded down.
  function usdcToAssetAmount(
    uint256 usdcAmount,
    uint256 price,
    int32 expo,
    uint8 assetDecimals,
    uint8 usdcDecimals
  ) internal pure returns (uint256) {
    int256 power = int256(uint256(assetDecimals)) - expo - int256(uint256(usdcDecimals));
    return _mulPow10Div(usdcAmount, power, price);
  }
}
