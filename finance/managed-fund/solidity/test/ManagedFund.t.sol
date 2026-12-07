// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {Test} from "forge-std/Test.sol";
import {IERC20Metadata} from "@openzeppelin/contracts/token/ERC20/extensions/IERC20Metadata.sol";
import {MockPyth} from "@pythnetwork/pyth-sdk-solidity/MockPyth.sol";

import {AssetRegistry} from "../contracts/AssetRegistry.sol";
import {FundFactory} from "../contracts/FundFactory.sol";
import {ISwapRouter} from "../contracts/ISwapRouter.sol";
import {ManagedFund} from "../contracts/ManagedFund.sol";
import {MockSwapRouter} from "../contracts/mocks/MockSwapRouter.sol";
import {MockToken} from "../contracts/mocks/MockToken.sol";

/// The same scenarios, with the same numbers, as the Solana program's tests in
/// `../anchor/programs/managed-fund/tests/managed_fund.rs`. TSLAx and NVDAx have eight decimals,
/// as the real tokens do, and USDC six, so basket amounts are eight-decimal minor units while
/// shares and USDC are six.
contract ManagedFundTest is Test {
  uint8 constant USDC_DECIMALS = 6;
  uint8 constant ASSET_DECIMALS = 8;
  int32 constant PYTH_EXPONENT = -8;
  uint64 constant DEFAULT_CONFIDENCE = 100_000;

  int64 constant TSLA_PRICE = 25_000_000_000; // $250 at PYTH_EXPONENT
  int64 constant NVDA_PRICE = 18_000_000_000; // $180 at PYTH_EXPONENT
  uint256 constant TSLA_RATE = 250_000_000; // router USDC minor units per whole token
  uint256 constant NVDA_RATE = 180_000_000;

  uint16 constant FEE_BPS = 100; // 1%
  uint16 constant SLIPPAGE_BPS = 100; // 1%
  uint16 constant REBALANCE_THRESHOLD_BPS = 200; // two percentage points
  uint256 constant FUND_INDEX = 0;

  uint256 constant SECONDS_PER_YEAR = 31_536_000;
  uint256 constant SECONDS_PER_DAY = 86_400;

  bytes32 constant TSLA_FEED = keccak256("Equity.US.TSLA/USD");
  bytes32 constant NVDA_FEED = keccak256("Equity.US.NVDA/USD");

  MockPyth pyth;
  MockToken usdc;
  MockToken tsla;
  MockToken nvda;
  MockSwapRouter router;
  AssetRegistry registry;
  FundFactory factory;
  ManagedFund fund;

  address victor = makeAddr("victor");
  address maria = makeAddr("maria");
  address alice = makeAddr("alice");
  address bob = makeAddr("bob");
  uint256 userCount;

  function setUp() public {
    _setUpWithTslaDecimals(ASSET_DECIMALS);
  }

  function _setUpWithTslaDecimals(uint8 tslaDecimals) internal {
    vm.warp(1_700_000_000);
    pyth = new MockPyth(60, 0);
    usdc = new MockToken("USD Coin", "USDC", USDC_DECIMALS);
    tsla = new MockToken("Tesla xStock", "TSLAx", tslaDecimals);
    nvda = new MockToken("NVIDIA xStock", "NVDAx", ASSET_DECIMALS);

    router = new MockSwapRouter(usdc);
    tsla.setMinter(address(router));
    nvda.setMinter(address(router));
    usdc.mint(address(router), 1_000_000_000_000); // the router's USDC treasury
    router.setRate(address(tsla), TSLA_RATE);
    router.setRate(address(nvda), NVDA_RATE);

    _setPrice(TSLA_FEED, TSLA_PRICE, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    _setPrice(NVDA_FEED, NVDA_PRICE, DEFAULT_CONFIDENCE, PYTH_EXPONENT);

    vm.startPrank(victor);
    registry = new AssetRegistry(pyth);
    registry.approveAsset(address(tsla), TSLA_FEED);
    registry.approveAsset(address(nvda), NVDA_FEED);
    vm.stopPrank();

    factory = new FundFactory();
  }

  // -----------------------------------------------------------------------------------------------
  // Helpers
  // -----------------------------------------------------------------------------------------------

  /// Publish a price. MockPyth keeps an update only if it is newer than the last, so the clock
  /// moves forward a second first.
  function _setPrice(bytes32 feed, int64 price, uint64 confidence, int32 expo) internal {
    vm.warp(block.timestamp + 1);
    bytes[] memory updates = new bytes[](1);
    updates[0] = pyth.createPriceFeedUpdateData(
      feed,
      price,
      confidence,
      expo,
      price,
      confidence,
      uint64(block.timestamp),
      0
    );
    pyth.updatePriceFeeds(updates);
  }

  function _setNvdaPrice(int64 price, uint256 rate) internal {
    _setPrice(NVDA_FEED, price, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    router.setRate(address(nvda), rate);
  }

  function _createFund(uint16 feeBps, uint16 slippageBps, uint16 thresholdBps) internal returns (ManagedFund) {
    vm.prank(maria);
    return factory.createFund(FUND_INDEX, registry, usdc, router, feeBps, slippageBps, thresholdBps);
  }

  function _standardFund() internal {
    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    vm.startPrank(maria);
    fund.addAsset(tsla, 4_000);
    fund.addAsset(nvda, 6_000);
    vm.stopPrank();
  }

  function _tslaOnlyFund() internal {
    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    vm.prank(maria);
    fund.addAsset(tsla, 4_000);
  }

  function _fundUser(uint256 usdcAmount) internal returns (address user) {
    user = makeAddr(string.concat("user", vm.toString(userCount++)));
    usdc.mint(user, usdcAmount);
  }

  function _deposit(address user, uint256 amount, uint256 minimumShares) internal returns (uint256 shares) {
    vm.startPrank(user);
    usdc.approve(address(fund), amount);
    shares = fund.deposit(amount, minimumShares);
    vm.stopPrank();
  }

  /// Approve, then expect the deposit to revert with `selector`.
  function _expectDepositRevert(address user, uint256 amount, uint256 minimumShares, bytes4 selector) internal {
    vm.startPrank(user);
    usdc.approve(address(fund), amount);
    vm.expectRevert(selector);
    fund.deposit(amount, minimumShares);
    vm.stopPrank();
  }

  function _withdraw(address user, uint256 shares, uint256 minUsdcOut) internal {
    vm.prank(user);
    fund.withdraw(shares, minUsdcOut);
  }

  function _rebalance(uint256 sellIndex, uint256 buyIndex) internal {
    vm.prank(makeAddr("stranger"));
    fund.rebalance(sellIndex, buyIndex);
  }

  function _expectRebalanceRevert(uint256 sellIndex, uint256 buyIndex, bytes4 selector) internal {
    vm.prank(makeAddr("stranger"));
    vm.expectRevert(selector);
    fund.rebalance(sellIndex, buyIndex);
  }

  function _holdings(uint256 assetIndex) internal view returns (uint256) {
    return fund.getAsset(assetIndex).holdings;
  }

  /// The fund's records equal its token balances: nothing was donated in these scenarios.
  function _assertHoldingsMatchBalances() internal view {
    assertEq(fund.usdcHoldings(), usdc.balanceOf(address(fund)), "USDC holdings");
    for (uint256 i = 0; i < fund.assetCount(); i++) {
      ManagedFund.Asset memory asset = fund.getAsset(i);
      assertEq(asset.holdings, asset.token.balanceOf(address(fund)), "asset holdings");
    }
  }

  /// What `owner` holds, valued in USDC minor units at the router's rates.
  function _valueInUsdc(address owner) internal view returns (uint256) {
    return
      usdc.balanceOf(owner) +
      (tsla.balanceOf(owner) * router.usdcPerToken(address(tsla))) /
      10 ** tsla.decimals() +
      (nvda.balanceOf(owner) * router.usdcPerToken(address(nvda))) /
      10 ** nvda.decimals();
  }

  // -----------------------------------------------------------------------------------------------
  // Creating the fund
  // -----------------------------------------------------------------------------------------------

  function test_initialize_and_add_assets() public {
    _standardFund();
    assertEq(address(factory.fundAt(FUND_INDEX)), address(fund));
    assertEq(fund.manager(), maria);
    assertEq(fund.assetCount(), 2);
    assertEq(fund.totalWeightBps(), 10_000);
    assertEq(fund.getAsset(0).weightBps, 4_000);
    assertEq(fund.getAsset(1).weightBps, 6_000);
    // The price feed comes from the registry, not from the manager.
    assertEq(fund.getAsset(0).priceId, TSLA_FEED);
    assertEq(fund.getAsset(1).priceId, NVDA_FEED);
  }

  function test_initialize_rejects_reused_index() public {
    _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    vm.prank(bob);
    vm.expectRevert(FundFactory.IndexTaken.selector);
    factory.createFund(FUND_INDEX, registry, usdc, router, FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
  }

  function test_initialize_rejects_excessive_fee() public {
    vm.expectRevert(ManagedFund.FeeTooHigh.selector);
    _createFund(1_001, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    _createFund(1_000, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
  }

  function test_initialize_rejects_excessive_slippage() public {
    vm.expectRevert(ManagedFund.SlippageConfigTooHigh.selector);
    _createFund(FEE_BPS, 1_001, REBALANCE_THRESHOLD_BPS);
    _createFund(FEE_BPS, 1_000, REBALANCE_THRESHOLD_BPS);
  }

  function test_initialize_rejects_threshold_out_of_range() public {
    uint16[3] memory thresholds = [uint16(0), 99, 2_001];
    for (uint256 i = 0; i < thresholds.length; i++) {
      vm.expectRevert(ManagedFund.RebalanceThresholdOutOfRange.selector);
      _createFund(FEE_BPS, SLIPPAGE_BPS, thresholds[i]);
    }
    _createFund(FEE_BPS, SLIPPAGE_BPS, 100);
  }

  function test_add_asset_rejects_unapproved() public {
    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    MockToken unapproved = new MockToken("Maria Coin", "MARIA", 8);
    vm.prank(maria);
    vm.expectRevert(ManagedFund.AssetNotApproved.selector);
    fund.addAsset(unapproved, 4_000);
  }

  function test_add_asset_rejects_duplicate() public {
    _tslaOnlyFund();
    vm.prank(maria);
    vm.expectRevert(ManagedFund.DuplicateAsset.selector);
    fund.addAsset(tsla, 1_000);
  }

  function test_add_asset_rejects_weight_overflow() public {
    _tslaOnlyFund();
    vm.prank(maria);
    vm.expectRevert(ManagedFund.WeightOverflow.selector);
    fund.addAsset(nvda, 7_000);
  }

  function test_add_asset_rejects_non_manager() public {
    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    vm.prank(bob);
    vm.expectRevert(ManagedFund.NotManager.selector);
    fund.addAsset(tsla, 4_000);
  }

  function test_add_asset_enforces_max_assets() public {
    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    uint256 maxAssets = fund.MAX_ASSETS();
    for (uint256 i = 0; i <= maxAssets; i++) {
      MockToken token = new MockToken("Asset", "A", 8);
      vm.prank(victor);
      registry.approveAsset(address(token), keccak256(abi.encode(i)));
      vm.prank(maria);
      if (i == maxAssets) vm.expectRevert(ManagedFund.TooManyAssets.selector);
      fund.addAsset(token, 0);
    }
    assertEq(fund.assetCount(), maxAssets);
  }

  // -----------------------------------------------------------------------------------------------
  // Deposits
  // -----------------------------------------------------------------------------------------------

  function test_deposit_first() public {
    _standardFund();
    uint256 amount = 1_000_000; // 1 USDC
    address user = _fundUser(amount);
    uint256 shares = _deposit(user, amount, amount);

    // First deposit is 1:1, then deployed at 40/60: 0.4 USDC to TSLAx, 0.6 to NVDAx.
    assertEq(shares, amount);
    assertEq(fund.balanceOf(user), amount);
    assertEq(usdc.balanceOf(address(fund)), 0);
    // 0.4 USDC / 250 = 0.0016 TSLAx; 0.6 USDC / 180 = 0.00333333 NVDAx (rounded down).
    assertEq(tsla.balanceOf(address(fund)), 160_000);
    assertEq(nvda.balanceOf(address(fund)), 333_333);
  }

  /// The first 1 USDC deposit leaves 160,000 TSLAx minor units, worth exactly 400,000 USDC minor
  /// units, and 333,333 NVDAx minor units, worth 599,999.4. Rounded down per asset the NAV would
  /// be 999,999 and a second 1 USDC deposit would mint 1,000,001 shares, one more than its USDC
  /// buys. Rounded up the NAV is 1,000,000 and the deposit mints 1,000,000.
  function test_deposit_values_assets_rounding_up() public {
    _standardFund();
    uint256 amount = 1_000_000;
    _deposit(_fundUser(amount), amount, amount);
    assertEq(fund.usdcHoldings(), 0);
    assertEq(_holdings(0), 160_000);
    assertEq(_holdings(1), 333_333);

    uint256 shares = _deposit(_fundUser(amount), amount, 1);
    assertEq(shares, 1_000_000, "a NAV rounded down per asset would have minted 1,000,001 shares");
    assertEq(fund.totalSupply(), 2_000_000);
  }

  function test_deposit_rejects_underallocated() public {
    // TSLAx at 40% only: the fund is not investable yet.
    _tslaOnlyFund();
    address user = _fundUser(10_000_000);
    _expectDepositRevert(user, 10_000_000, 1, ManagedFund.FundNotFullyAllocated.selector);

    // Bring TSLAx to 100%; the deposit now goes through and deploys entirely into TSLAx.
    vm.prank(maria);
    fund.setWeight(0, 10_000);
    _deposit(user, 10_000_000, 1);
    // 10 USDC / 250 = 0.04 TSLAx, with no idle USDC left.
    assertEq(tsla.balanceOf(address(fund)), 4_000_000);
    assertEq(usdc.balanceOf(address(fund)), 0);
  }

  /// The router quotes TSLAx far worse than the oracle. The deposit's TSLAx leg asks for at least
  /// the oracle amount less 1%, the router refuses, and the whole deposit reverts.
  function test_deposit_rejects_slippage() public {
    _standardFund();
    router.setRate(address(tsla), 300_000_000);
    _expectDepositRevert(_fundUser(10_000_000), 10_000_000, 1, MockSwapRouter.SlippageExceeded.selector);
  }

  function test_deposit_rejects_minimum_shares() public {
    _standardFund();
    _expectDepositRevert(_fundUser(10_000_000), 10_000_000, 10_000_001, ManagedFund.SlippageTooHigh.selector);
  }

  function test_deposit_fair_pricing() public {
    _standardFund();
    // Alice deposits 900 USDC: 900,000,000 shares, deployed to 1.44 TSLAx + 3.0 NVDAx.
    address first = _fundUser(900_000_000);
    assertEq(_deposit(first, 900_000_000, 1), 900_000_000);

    // NVDAx rises 180 -> 200. NAV = 1.44 * 250 + 3.0 * 200 = 960 USDC.
    _setNvdaPrice(20_000_000_000, 200_000_000);

    // Bob deposits 480 USDC at the higher NAV: 480 * 900 / 960 = 450,000,000 shares.
    address second = _fundUser(480_000_000);
    assertEq(_deposit(second, 480_000_000, 1), 450_000_000);
    assertEq(fund.balanceOf(first), 900_000_000);
    assertEq(fund.totalSupply(), 1_350_000_000);
  }

  /// A leg that spends USDC and buys none of its asset would mint shares against no recorded
  /// value. With TSLAx at 100% and $250, a one-minor-unit deposit buys zero TSLAx.
  function test_deposit_rejects_leg_that_buys_nothing() public {
    _tslaOnlyFund();
    vm.prank(maria);
    fund.setWeight(0, 10_000);
    _expectDepositRevert(_fundUser(1), 1, 0, ManagedFund.DepositTooSmall.selector);
    assertEq(fund.totalSupply(), 0);

    // 1 USDC buys 0.004 TSLAx.
    _deposit(_fundUser(1_000_000), 1_000_000, 1);
    assertEq(_holdings(0), 400_000);
  }

  // -----------------------------------------------------------------------------------------------
  // Fees
  // -----------------------------------------------------------------------------------------------

  function test_collect_fees() public {
    _standardFund();
    _deposit(_fundUser(1_000_000_000), 1_000_000_000, 1);
    vm.warp(fund.lastFeeAccrualTimestamp() + SECONDS_PER_YEAR);
    vm.prank(makeAddr("stranger"));
    fund.collectFees();
    // 1% of 1,000,000,000 = 10,000,000 fee shares, exactly.
    assertEq(fund.balanceOf(maria), 10_000_000);
    assertEq(fund.totalSupply(), 1_010_000_000);
  }

  /// One day of a 1% fee on 1,000,000,000 shares is 27,397.26 shares; the manager gets 27,398.
  function test_collect_fees_rounds_up() public {
    _standardFund();
    _deposit(_fundUser(1_000_000_000), 1_000_000_000, 1);
    vm.warp(fund.lastFeeAccrualTimestamp() + SECONDS_PER_DAY);
    fund.collectFees();
    assertEq(fund.balanceOf(maria), 27_398);
    assertEq(fund.totalSupply(), 1_000_027_398);
  }

  // -----------------------------------------------------------------------------------------------
  // Withdrawals
  // -----------------------------------------------------------------------------------------------

  function test_withdraw() public {
    _standardFund();
    address user = _fundUser(10_000_000);
    uint256 shares = _deposit(user, 10_000_000, 1);
    _withdraw(user, shares, 0);
    // The only holder takes everything, in kind: 0.016 TSLAx and 0.03333333 NVDAx, no USDC. No
    // account has to exist first to receive a token.
    assertEq(usdc.balanceOf(user), 0);
    assertEq(tsla.balanceOf(user), 1_600_000);
    assertEq(nvda.balanceOf(user), 3_333_333);
  }

  function test_withdraw_rejects_slippage() public {
    _standardFund();
    address user = _fundUser(10_000_000);
    uint256 shares = _deposit(user, 10_000_000, 1);
    // The deposit was fully deployed, so the USDC payout is 0; demanding any USDC must revert.
    vm.prank(user);
    vm.expectRevert(ManagedFund.UsdcSlippage.selector);
    fund.withdraw(shares, 1);
  }

  // -----------------------------------------------------------------------------------------------
  // Weights
  // -----------------------------------------------------------------------------------------------

  function test_set_weight_retire() public {
    _standardFund();
    // Retire NVDAx. Total drops to 4,000, so deposits stop.
    vm.prank(maria);
    fund.setWeight(1, 0);
    assertEq(fund.totalWeightBps(), 4_000);
    address user = _fundUser(100_000_000);
    _expectDepositRevert(user, 100_000_000, 1, ManagedFund.FundNotFullyAllocated.selector);

    // Reassign the weight to TSLAx; deposits reopen and never touch NVDAx.
    vm.prank(maria);
    fund.setWeight(0, 10_000);
    _deposit(user, 100_000_000, 1);
    assertEq(tsla.balanceOf(address(fund)), 40_000_000);
    assertEq(nvda.balanceOf(address(fund)), 0);
    assertEq(usdc.balanceOf(address(fund)), 0);
  }

  function test_set_weight_rejects_overflow() public {
    _standardFund();
    vm.prank(maria);
    vm.expectRevert(ManagedFund.WeightOverflow.selector);
    fund.setWeight(0, 6_000);
  }

  function test_set_weight_rejects_non_manager() public {
    _standardFund();
    vm.prank(bob);
    vm.expectRevert(ManagedFund.NotManager.selector);
    fund.setWeight(0, 5_000);
  }

  // -----------------------------------------------------------------------------------------------
  // Rebalancing
  // -----------------------------------------------------------------------------------------------

  function test_rebalance() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);

    // NVDAx rises 180 -> 200, pushing the basket to 37.5 / 62.5 by value.
    _setNvdaPrice(20_000_000_000, 200_000_000);

    // A stranger rebalances. NVDAx is $24 over its $576 target and TSLAx $24 under its $384
    // target, so the fund sells 0.12 NVDAx for 24 USDC and buys 0.096 TSLAx with it.
    _rebalance(1, 0);
    assertEq(tsla.balanceOf(address(fund)), 153_600_000);
    assertEq(nvda.balanceOf(address(fund)), 288_000_000);
    assertEq(usdc.balanceOf(address(fund)), 0);
  }

  /// With NVDAx at $200.00000001 the trade sells 11,999,999 NVDAx minor units, worth
  /// 23,999,998.0012 USDC minor units; the 1% tolerance keeps 23,759,998.001188, so the floor is
  /// 23,759,999. A router paying 23,759,998 is refused; one paying 23,759,999 goes through.
  function test_rebalance_sell_floor_rounds_up() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);

    _setNvdaPrice(20_000_000_001, 198_000_000);
    _expectRebalanceRevert(1, 0, MockSwapRouter.SlippageExceeded.selector);

    router.setRate(address(nvda), 198_000_009);
    _rebalance(1, 0);
    assertEq(_holdings(1), 300_000_000 - 11_999_999);
    assertEq(_holdings(0), 144_000_000 + 9_503_999);
    assertEq(fund.usdcHoldings(), 0);
    _assertHoldingsMatchBalances();
  }

  function test_rebalance_refuses_fund_at_target() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);
    _expectRebalanceRevert(1, 0, ManagedFund.DriftBelowThreshold.selector);
    _expectRebalanceRevert(0, 1, ManagedFund.DriftBelowThreshold.selector);
  }

  /// NVDAx 180 -> 185: 555 of a 915 fund is 60.66%, under the two-point threshold.
  function test_rebalance_refuses_drift_below_threshold() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);
    _setNvdaPrice(18_500_000_000, 185_000_000);
    _expectRebalanceRevert(1, 0, ManagedFund.DriftBelowThreshold.selector);
    assertEq(_holdings(1), 300_000_000);
  }

  function test_rebalance_cannot_churn() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);
    _setNvdaPrice(20_000_000_000, 200_000_000);
    _rebalance(1, 0);
    uint256 tslaAfter = _holdings(0);
    uint256 nvdaAfter = _holdings(1);

    _expectRebalanceRevert(1, 0, ManagedFund.DriftBelowThreshold.selector);
    _expectRebalanceRevert(0, 1, ManagedFund.DriftBelowThreshold.selector);
    assertEq(_holdings(0), tslaAfter);
    assertEq(_holdings(1), nvdaAfter);
  }

  /// Two assets cannot show this, since when one is over its target the other is under by the
  /// same amount, so the fund holds a third, at 40/40/20.
  function test_rebalance_refuses_buying_overweight_asset() public {
    MockToken third = new MockToken("Third", "THIRD", ASSET_DECIMALS);
    third.setMinter(address(router));
    router.setRate(address(third), 100_000_000); // $100
    bytes32 thirdFeed = keccak256("THIRD/USD");
    _setPrice(thirdFeed, 10_000_000_000, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    vm.prank(victor);
    registry.approveAsset(address(third), thirdFeed);

    fund = _createFund(FEE_BPS, SLIPPAGE_BPS, REBALANCE_THRESHOLD_BPS);
    vm.startPrank(maria);
    fund.addAsset(tsla, 4_000);
    fund.addAsset(nvda, 4_000);
    fund.addAsset(third, 2_000);
    vm.stopPrank();
    _deposit(_fundUser(1_000_000_000), 1_000_000_000, 1);

    // NVDAx and the third asset both rise 30%; only TSLAx is under its target.
    _setNvdaPrice(23_400_000_000, 234_000_000);
    _setPrice(thirdFeed, 13_000_000_000, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    router.setRate(address(third), 130_000_000);

    _expectRebalanceRevert(1, 2, ManagedFund.NotUnderweight.selector);
    _expectRebalanceRevert(1, 1, ManagedFund.SameAsset.selector);
    _rebalance(1, 0);
    assertGt(_holdings(0), 160_000_000);
  }

  /// A retired asset needs no threshold: selling it to zero can happen only once.
  function test_rebalance_sells_retired_asset() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);
    vm.startPrank(maria);
    fund.setWeight(1, 0);
    fund.setWeight(0, 10_000);
    vm.stopPrank();

    // NVDAx falls to $1: 3 NVDAx are $3 of a $363 fund, under the threshold.
    _setNvdaPrice(100_000_000, 1_000_000);
    _rebalance(1, 0);
    // All 3 NVDAx sold for 3 USDC, which bought 0.012 TSLAx.
    assertEq(_holdings(1), 0);
    assertEq(_holdings(0), 145_200_000);
    assertEq(fund.usdcHoldings(), 0);
    _assertHoldingsMatchBalances();
    _expectRebalanceRevert(1, 0, ManagedFund.DriftBelowThreshold.selector);
  }

  // -----------------------------------------------------------------------------------------------
  // Donations
  // -----------------------------------------------------------------------------------------------

  /// The first-depositor inflation attack: a dust deposit, a donation straight to the fund's
  /// address, then a 1,000 USDC deposit with no share floor. The fund prices shares from its
  /// recorded holdings, so the victim gets exactly the shares they would have got without the
  /// donation, and the donation is never paid out.
  function test_donation_does_not_inflate_share_price() public {
    _standardFund();
    uint256 donation = 1_000_000_000;
    uint256 victimDeposit = 1_000_000_000;

    // One minor unit: both 40/60 legs round to zero USDC and are skipped.
    address attacker = _fundUser(1 + donation);
    assertEq(_deposit(attacker, 1, 0), 1);
    assertEq(fund.usdcHoldings(), 1);

    // The donation is a plain transfer that never calls the fund.
    vm.prank(attacker);
    usdc.transfer(address(fund), donation);
    assertEq(usdc.balanceOf(address(fund)), 1 + donation);
    assertEq(fund.usdcHoldings(), 1, "a donation is not recorded");

    // Priced from the recorded NAV of one minor unit against one share. Priced from the balance
    // it would have been 1,000,000,000 * 1 / 1,000,000,001 = 0 shares.
    address victim = _fundUser(victimDeposit);
    uint256 victimShares = _deposit(victim, victimDeposit, 0);
    assertEq(victimShares, victimDeposit);

    _withdraw(victim, victimShares, 0);
    assertGe(_valueInUsdc(victim) + 1_000, victimDeposit);

    _withdraw(attacker, 1, 0);
    assertLt(_valueInUsdc(attacker), 1_000);
    assertEq(fund.totalSupply(), 0);
    assertEq(fund.usdcHoldings(), 0);
    assertGe(usdc.balanceOf(address(fund)), donation);
  }

  /// Donated NVDAx cannot push NVDAx over its target, and donated USDC is never spent.
  function test_rebalance_ignores_donations() public {
    _standardFund();
    _deposit(_fundUser(900_000_000), 900_000_000, 1);

    // The donor gets NVDAx the way anyone can: deposit, then withdraw in kind.
    address donor = _fundUser(200_000_000);
    uint256 donorShares = _deposit(donor, 100_000_000, 1);
    _withdraw(donor, donorShares, 0);
    uint256 donatedNvda = nvda.balanceOf(donor);
    assertGt(donatedNvda, 0);
    vm.startPrank(donor);
    nvda.transfer(address(fund), donatedNvda);
    usdc.transfer(address(fund), 100_000_000);
    vm.stopPrank();

    _expectRebalanceRevert(1, 0, ManagedFund.DriftBelowThreshold.selector);

    _setNvdaPrice(20_000_000_000, 200_000_000);
    _rebalance(1, 0);
    assertEq(fund.usdcHoldings(), 0);
    assertEq(usdc.balanceOf(address(fund)), 100_000_000);
    assertEq(_holdings(1) + donatedNvda, nvda.balanceOf(address(fund)));
  }

  // -----------------------------------------------------------------------------------------------
  // Prices
  // -----------------------------------------------------------------------------------------------

  /// A price more than 60 seconds old is not traded on, but withdraw reads no price.
  function test_stale_price_rejected() public {
    _standardFund();
    address user = _fundUser(1_800_000_000);
    uint256 shares = _deposit(user, 900_000_000, 1);

    vm.warp(block.timestamp + 61);
    _expectDepositRevert(user, 900_000_000, 1, ManagedFund.StalePriceFeed.selector);

    _withdraw(user, shares, 0);
    assertEq(tsla.balanceOf(user), 144_000_000);
    assertEq(nvda.balanceOf(user), 300_000_000);
  }

  /// With NVDAx's confidence interval at 2% of its price, deposit and rebalance refuse, but
  /// withdraw still pays out in kind. A band of exactly 1% is accepted.
  function test_wide_confidence_price_rejected() public {
    _standardFund();
    address first = _fundUser(900_000_000);
    _deposit(first, 900_000_000, 1);

    _setNvdaPrice(20_000_000_000, 200_000_000);
    _setPrice(NVDA_FEED, 20_000_000_000, 400_000_000, PYTH_EXPONENT);
    _setPrice(TSLA_FEED, TSLA_PRICE, DEFAULT_CONFIDENCE, PYTH_EXPONENT);

    _expectDepositRevert(_fundUser(480_000_000), 480_000_000, 1, ManagedFund.OracleConfidenceTooWide.selector);
    _expectRebalanceRevert(1, 0, ManagedFund.OracleConfidenceTooWide.selector);

    _withdraw(first, 450_000_000, 0);
    assertEq(tsla.balanceOf(first), 72_000_000);
    assertEq(nvda.balanceOf(first), 150_000_000);

    // A $2 interval is exactly 1%: the rebalance sells 0.06 NVDAx for 12 USDC, buys 0.048 TSLAx.
    _setPrice(NVDA_FEED, 20_000_000_000, 200_000_000, PYTH_EXPONENT);
    _rebalance(1, 0);
    assertEq(_holdings(0), 76_800_000);
    assertEq(_holdings(1), 144_000_000);
    _assertHoldingsMatchBalances();
  }

  function test_valuation_scales_by_decimals_and_exponent() public {
    _runStoryWithTslaDecimals(ASSET_DECIMALS);
  }

  function test_valuation_scales_by_nine_decimals_and_exponent() public {
    _runStoryWithTslaDecimals(9);
  }

  /// The deposit, rebalance and second deposit with TSLAx priced by an exponent -5 feed, as
  /// Pyth's US equity feeds are, and minted at `tslaDecimals`. The share counts match the story.
  function _runStoryWithTslaDecimals(uint8 tslaDecimals) internal {
    _setUpWithTslaDecimals(tslaDecimals);
    _setPrice(TSLA_FEED, 25_000_000, DEFAULT_CONFIDENCE / 1_000, -5); // $250
    _setPrice(NVDA_FEED, NVDA_PRICE, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    _standardFund();
    uint256 tslaUnit = 10 ** tslaDecimals;

    assertEq(_deposit(_fundUser(900_000_000), 900_000_000, 1), 900_000_000);
    assertEq(_holdings(0), (144 * tslaUnit) / 100);
    assertEq(_holdings(1), 300_000_000);

    _setNvdaPrice(20_000_000_000, 200_000_000);
    _setPrice(TSLA_FEED, 25_000_000, DEFAULT_CONFIDENCE / 1_000, -5);
    _rebalance(1, 0);
    assertEq(_holdings(0), (1_536 * tslaUnit) / 1_000);
    assertEq(_holdings(1), 288_000_000);

    assertEq(_deposit(_fundUser(480_000_000), 480_000_000, 1), 450_000_000);
    assertEq(_holdings(0), (2_304 * tslaUnit) / 1_000);
    assertEq(_holdings(1), 432_000_000);
    _assertHoldingsMatchBalances();
  }

  // -----------------------------------------------------------------------------------------------
  // The whole story
  // -----------------------------------------------------------------------------------------------

  function test_full_lifecycle() public {
    _standardFund();

    // Alice deposits 900 USDC: 900,000,000 shares, deployed to 1.44 TSLAx + 3.0 NVDAx.
    usdc.mint(alice, 900_000_000);
    assertEq(_deposit(alice, 900_000_000, 1), 900_000_000);
    assertEq(tsla.balanceOf(address(fund)), 144_000_000);
    assertEq(nvda.balanceOf(address(fund)), 300_000_000);
    _assertHoldingsMatchBalances();

    // NVDAx 180 -> 200; the basket drifts to 37.5 / 62.5. Rebalance back to 40/60.
    _setNvdaPrice(20_000_000_000, 200_000_000);
    _setPrice(TSLA_FEED, TSLA_PRICE, DEFAULT_CONFIDENCE, PYTH_EXPONENT);
    _rebalance(1, 0);
    assertEq(tsla.balanceOf(address(fund)), 153_600_000);
    assertEq(nvda.balanceOf(address(fund)), 288_000_000);
    _assertHoldingsMatchBalances();

    // Bob deposits 480 USDC at a NAV of 960: 450,000,000 shares, deployed 40/60.
    usdc.mint(bob, 480_000_000);
    assertEq(_deposit(bob, 480_000_000, 1), 450_000_000);
    assertEq(tsla.balanceOf(address(fund)), 230_400_000);
    assertEq(nvda.balanceOf(address(fund)), 432_000_000);
    _assertHoldingsMatchBalances();

    // A year after the fund opened, the manager collects 1% of 1,350,000,000 = 13,500,000 shares.
    vm.warp(fund.lastFeeAccrualTimestamp() + SECONDS_PER_YEAR);
    fund.collectFees();
    assertEq(fund.balanceOf(maria), 13_500_000);
    assertEq(fund.totalSupply(), 1_363_500_000);

    // Alice withdraws all 900,000,000 shares in kind: her 900/1363.5 slice of each holding,
    // rounded down: 1.52079207 TSLAx and 2.85148514 NVDAx.
    _withdraw(alice, 900_000_000, 0);
    assertEq(tsla.balanceOf(alice), 152_079_207);
    assertEq(nvda.balanceOf(alice), 285_148_514);
    assertEq(usdc.balanceOf(alice), 0);
    assertEq(fund.totalSupply(), 463_500_000);
    _assertHoldingsMatchBalances();
  }
}
