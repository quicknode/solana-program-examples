// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import {IERC20Metadata} from "@openzeppelin/contracts/token/ERC20/extensions/IERC20Metadata.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {Math} from "@openzeppelin/contracts/utils/math/Math.sol";
import {IPyth} from "@pythnetwork/pyth-sdk-solidity/IPyth.sol";
import {PythStructs} from "@pythnetwork/pyth-sdk-solidity/PythStructs.sol";

import {AssetRegistry} from "./AssetRegistry.sol";
import {ISwapRouter} from "./ISwapRouter.sol";
import {Valuation} from "./Valuation.sol";

/// @title ManagedFund
/// @notice A manager-run fund, the onchain equivalent of a mutual fund. Investors deposit USDC
/// and receive shares; each deposit is swapped into the fund's basket of assets at its target
/// weights in the same transaction. The manager chooses assets the registry's curator approved
/// and sets their weights. Anyone may rebalance once prices push the basket off target, and the
/// fund sizes the trade. The manager earns an annual fee paid in newly minted shares. Investors
/// withdraw a proportional slice of every holding, in kind.
///
/// The contract is its own share token: `ManagedFund` is an ERC-20, and holding 1% of its supply
/// means owning 1% of everything the fund holds. One contract is deployed per fund, by
/// `FundFactory`.
///
/// The fund values itself from the holdings it has recorded (`usdcHoldings` and each asset's
/// `holdings`), never from its token balances. Deposits, swaps and withdrawals update the
/// records with what each transfer actually moved. Tokens sent straight to the fund's address
/// change a balance and nothing the fund reads, which defeats the first-depositor inflation
/// attack, and they are never paid out or traded.
contract ManagedFund is ERC20, ReentrancyGuard {
  using SafeERC20 for IERC20Metadata;

  /// Highest annual management fee, in basis points (10%). The fee is paid in minted shares,
  /// which dilutes every holder, so an uncapped fee would let a manager drain the fund.
  uint16 public constant MAX_FEE_BPS = 1_000;

  /// Highest slippage tolerance, in basis points (10%), so the oracle bound stays meaningful.
  uint16 public constant MAX_SLIPPAGE_BPS = 1_000;

  /// Rebalance threshold bounds, in basis points of the fund's value. Below one percentage point
  /// anyone could trade the fund on every small move and bleed it through slippage; above twenty
  /// the target weights stop describing what the fund holds.
  uint16 public constant MIN_REBALANCE_THRESHOLD_BPS = 100;
  uint16 public constant MAX_REBALANCE_THRESHOLD_BPS = 2_000;

  /// Most assets a fund can hold. `deposit` and `rebalance` loop over every asset, so the cap
  /// bounds their gas cost.
  uint256 public constant MAX_ASSETS = 16;

  /// Oldest Pyth price the fund will trade on, in seconds.
  uint256 public constant MAX_PRICE_AGE_SECONDS = 60;

  /// Widest Pyth confidence interval the fund will trade on, as basis points of the price (1%).
  uint256 public constant MAX_CONFIDENCE_BPS = 100;

  uint256 internal constant BPS = 10_000;
  uint256 internal constant SECONDS_PER_YEAR = 31_536_000;

  struct Asset {
    IERC20Metadata token;
    uint8 decimals;
    bytes32 priceId;
    uint16 weightBps;
    uint256 holdings;
  }

  /// One asset's price and the value of its recorded holdings, read once per call.
  struct Quote {
    uint256 price;
    int32 expo;
    uint256 value;
  }

  /// Set once at deployment and stored in the contract's code, not its storage.
  uint256 public immutable index;
  address public immutable manager;
  AssetRegistry public immutable registry;
  IPyth public immutable pyth;
  IERC20Metadata public immutable usdc;
  uint8 public immutable usdcDecimals;
  ISwapRouter public immutable swapRouter;
  uint16 public immutable feeBps;
  uint16 public immutable maxSlippageBps;
  uint16 public immutable rebalanceThresholdBps;

  /// The USDC the fund has accounted for. Not `usdc.balanceOf(address(this))`.
  uint256 public usdcHoldings;
  uint256 public lastFeeAccrualTimestamp;
  uint16 public totalWeightBps;
  Asset[] internal assets;
  mapping(address token => bool) public isAsset;

  event AssetAdded(uint256 indexed assetIndex, address indexed token, uint16 weightBps);
  event WeightSet(uint256 indexed assetIndex, uint16 weightBps);
  event Deposited(address indexed investor, uint256 usdcAmount, uint256 shares);
  event Rebalanced(uint256 indexed sellIndex, uint256 indexed buyIndex, uint256 sold, uint256 bought);
  event FeesCollected(uint256 feeShares);
  event Withdrawn(address indexed investor, uint256 shares);

  error NotManager();
  error FeeTooHigh();
  error SlippageConfigTooHigh();
  error RebalanceThresholdOutOfRange();
  error AssetNotApproved();
  error DuplicateAsset();
  error TooManyAssets();
  error WeightOverflow();
  error InvalidAssetIndex();
  error FundNotFullyAllocated();
  error ZeroDeposit();
  error SlippageTooHigh();
  error DepositTooSmall();
  error UsdcSlippage();
  error ZeroShares();
  error ZeroTotalShares();
  error NoTimeElapsed();
  error SameAsset();
  error DriftBelowThreshold();
  error NotUnderweight();
  error InsufficientHoldings();
  error NegativePrice();
  error StalePriceFeed();
  error OracleConfidenceTooWide();

  modifier onlyManager() {
    if (msg.sender != manager) revert NotManager();
    _;
  }

  constructor(
    uint256 index_,
    address manager_,
    AssetRegistry registry_,
    IERC20Metadata usdc_,
    ISwapRouter swapRouter_,
    uint16 feeBps_,
    uint16 maxSlippageBps_,
    uint16 rebalanceThresholdBps_
  ) ERC20("Managed Fund Share", "MFS") {
    if (feeBps_ > MAX_FEE_BPS) revert FeeTooHigh();
    if (maxSlippageBps_ > MAX_SLIPPAGE_BPS) revert SlippageConfigTooHigh();
    if (rebalanceThresholdBps_ < MIN_REBALANCE_THRESHOLD_BPS || rebalanceThresholdBps_ > MAX_REBALANCE_THRESHOLD_BPS) {
      revert RebalanceThresholdOutOfRange();
    }
    index = index_;
    manager = manager_;
    registry = registry_;
    pyth = registry_.pyth();
    usdc = usdc_;
    usdcDecimals = usdc_.decimals();
    swapRouter = swapRouter_;
    feeBps = feeBps_;
    maxSlippageBps = maxSlippageBps_;
    rebalanceThresholdBps = rebalanceThresholdBps_;
    lastFeeAccrualTimestamp = block.timestamp;
  }

  /// Shares count in USDC's six decimals: the first deposit mints one share per USDC minor unit.
  function decimals() public pure override returns (uint8) {
    return 6;
  }

  function assetCount() external view returns (uint256) {
    return assets.length;
  }

  function getAsset(uint256 assetIndex) external view returns (Asset memory) {
    return assets[assetIndex];
  }

  // ---------------------------------------------------------------------------------------------
  // Manager
  // ---------------------------------------------------------------------------------------------

  /// @notice Add a curator-approved token at the next index, with a target weight. The price
  /// feed is copied from the registry, never supplied by the manager. Deposits stay closed
  /// until the weights sum to exactly 10,000.
  function addAsset(IERC20Metadata token, uint16 weightBps) external onlyManager {
    if (assets.length >= MAX_ASSETS) revert TooManyAssets();
    if (isAsset[address(token)]) revert DuplicateAsset();
    bytes32 priceId = registry.priceIdOf(address(token));
    if (priceId == bytes32(0)) revert AssetNotApproved();
    uint256 newTotal = uint256(totalWeightBps) + weightBps;
    if (newTotal > BPS) revert WeightOverflow();

    assets.push(
      Asset({token: token, decimals: token.decimals(), priceId: priceId, weightBps: weightBps, holdings: 0})
    );
    isAsset[address(token)] = true;
    totalWeightBps = uint16(newTotal);
    emit AssetAdded(assets.length - 1, address(token), weightBps);
  }

  /// @notice Change an asset's target weight, or set it to zero to retire the asset. A retired
  /// asset keeps its index, deposits stop buying it, and `rebalance` may sell all of it whatever
  /// the threshold. No tokens move here.
  function setWeight(uint256 assetIndex, uint16 weightBps) external onlyManager {
    if (assetIndex >= assets.length) revert InvalidAssetIndex();
    Asset storage asset = assets[assetIndex];
    uint256 newTotal = uint256(totalWeightBps) - asset.weightBps + weightBps;
    if (newTotal > BPS) revert WeightOverflow();
    asset.weightBps = weightBps;
    totalWeightBps = uint16(newTotal);
    emit WeightSet(assetIndex, weightBps);
  }

  // ---------------------------------------------------------------------------------------------
  // Investors
  // ---------------------------------------------------------------------------------------------

  /// @notice Deposit USDC, receive shares priced at net asset value, and have the USDC swapped
  /// into the basket at its target weights in the same transaction. The caller approves the fund
  /// to pull `usdcAmount` first. The first deposit mints one share per USDC minor unit; later
  /// deposits mint `usdcAmount * totalSupply / NAV`, rounded down.
  function deposit(uint256 usdcAmount, uint256 minimumShares) external nonReentrant returns (uint256 shares) {
    if (usdcAmount == 0) revert ZeroDeposit();
    if (totalWeightBps != BPS) revert FundNotFullyAllocated();

    // NAV over every asset, each valued rounding up so NAV is never understated.
    (uint256 nav, Quote[] memory quotes) = _valueHoldings(true);

    uint256 supply = totalSupply();
    shares = supply == 0 ? usdcAmount : (usdcAmount * supply) / nav;
    if (shares < minimumShares) revert SlippageTooHigh();

    usdc.safeTransferFrom(msg.sender, address(this), usdcAmount);
    usdcHoldings += usdcAmount;

    // Swap a weight-sized slice of the deposit into each asset, each under a minimum output
    // computed from the oracle price and the fund's slippage tolerance.
    for (uint256 i = 0; i < quotes.length; i++) {
      Asset storage asset = assets[i];
      if (asset.weightBps == 0) continue;
      uint256 deployUsdc = (usdcAmount * asset.weightBps) / BPS;
      if (deployUsdc == 0) continue;

      uint256 expectedOut = Valuation.usdcToAssetAmount(deployUsdc, quotes[i].price, quotes[i].expo, asset.decimals, usdcDecimals);
      uint256 minimumOut = (expectedOut * (BPS - maxSlippageBps)) / BPS;

      (uint256 received, uint256 spent) = _buy(asset.token, deployUsdc, minimumOut);
      // A leg that spends USDC and buys nothing would mint shares against no recorded value,
      // and every later deposit would divide by a zero NAV.
      if (received == 0) revert DepositTooSmall();
      asset.holdings += received;
      usdcHoldings -= spent;
    }

    _mint(msg.sender, shares);
    emit Deposited(msg.sender, usdcAmount, shares);
  }

  /// @notice Burn shares and receive the same fraction of the fund's recorded USDC and of every
  /// asset, rounded down in the fund's favour. Reads no price, so investors can always leave.
  function withdraw(uint256 sharesToBurn, uint256 minUsdcOut) external nonReentrant {
    if (sharesToBurn == 0) revert ZeroShares();
    uint256 supply = totalSupply();
    if (supply == 0) revert ZeroTotalShares();

    uint256 usdcOut = (usdcHoldings * sharesToBurn) / supply;
    if (usdcOut < minUsdcOut) revert UsdcSlippage();

    _burn(msg.sender, sharesToBurn);

    // Every record shrinks before any token moves.
    uint256 count = assets.length;
    uint256[] memory assetOut = new uint256[](count);
    usdcHoldings -= usdcOut;
    for (uint256 i = 0; i < count; i++) {
      assetOut[i] = (assets[i].holdings * sharesToBurn) / supply;
      assets[i].holdings -= assetOut[i];
    }

    if (usdcOut > 0) usdc.safeTransfer(msg.sender, usdcOut);
    for (uint256 i = 0; i < count; i++) {
      if (assetOut[i] > 0) assets[i].token.safeTransfer(msg.sender, assetOut[i]);
    }
    emit Withdrawn(msg.sender, sharesToBurn);
  }

  // ---------------------------------------------------------------------------------------------
  // Anyone
  // ---------------------------------------------------------------------------------------------

  /// @notice Mint the management fee accrued since the last collection to the manager:
  /// `ceil(totalSupply * feeBps * elapsed / (10,000 * SECONDS_PER_YEAR))`. Rounds up, so the
  /// holders, not the manager, bear the rounding. Anyone may call it.
  function collectFees() external nonReentrant {
    if (block.timestamp <= lastFeeAccrualTimestamp) revert NoTimeElapsed();
    uint256 elapsed = block.timestamp - lastFeeAccrualTimestamp;
    uint256 feeShares = Math.mulDiv(totalSupply() * feeBps, elapsed, BPS * SECONDS_PER_YEAR, Math.Rounding.Ceil);
    lastFeeAccrualTimestamp = block.timestamp;
    if (feeShares == 0) return;
    _mint(manager, feeShares);
    emit FeesCollected(feeShares);
  }

  /// @notice Sell an asset that has drifted above its target weight and buy one below its
  /// target. The asset sold must sit above its target by at least `rebalanceThresholdBps` of the
  /// fund's value (or be retired and still held); the asset bought must sit below its own. The
  /// fund trades the smaller of the two gaps, so neither asset ends past its target, and spends
  /// only what the sale brought in. The caller chooses only the pair; a fund at its targets has
  /// no trade to make, so nobody can churn it.
  function rebalance(uint256 sellIndex, uint256 buyIndex) external nonReentrant {
    if (sellIndex == buyIndex) revert SameAsset();
    if (sellIndex >= assets.length || buyIndex >= assets.length) revert InvalidAssetIndex();

    (uint256 nav, Quote[] memory quotes) = _valueHoldings(false);
    uint256 sellAmount = _rebalanceSellAmount(nav, quotes, sellIndex, buyIndex);

    Asset storage sell = assets[sellIndex];
    Asset storage buy = assets[buyIndex];
    uint256 keepBps = BPS - maxSlippageBps;

    // Sell leg: USDC out within the tolerance of the oracle value of what is sold, rounded up.
    uint256 minimumUsdc = Valuation.assetValueShareInUsdcRoundedUp(
      sellAmount,
      quotes[sellIndex].price,
      quotes[sellIndex].expo,
      sell.decimals,
      usdcDecimals,
      keepBps
    );
    (uint256 sold, uint256 usdcReceived) = _sell(sell.token, sellAmount, minimumUsdc);
    sell.holdings -= sold;
    usdcHoldings += usdcReceived;

    // Buy leg: spend exactly what the sale brought in, so donated USDC is never invested.
    uint256 expectedBuy = Valuation.usdcToAssetAmount(
      usdcReceived,
      quotes[buyIndex].price,
      quotes[buyIndex].expo,
      buy.decimals,
      usdcDecimals
    );
    (uint256 bought, uint256 usdcSpent) = _buy(buy.token, usdcReceived, (expectedBuy * keepBps) / BPS);
    buy.holdings += bought;
    usdcHoldings -= usdcSpent;

    emit Rebalanced(sellIndex, buyIndex, sold, bought);
  }

  // ---------------------------------------------------------------------------------------------
  // Internal
  // ---------------------------------------------------------------------------------------------

  /// Price every asset and value its recorded holdings. Returns NAV: recorded USDC plus every
  /// asset's value, each rounded up when `roundUp` is set.
  function _valueHoldings(bool roundUp) internal view returns (uint256 nav, Quote[] memory quotes) {
    uint256 count = assets.length;
    quotes = new Quote[](count);
    nav = usdcHoldings;
    for (uint256 i = 0; i < count; i++) {
      Asset storage asset = assets[i];
      (uint256 price, int32 expo) = _loadPrice(asset.priceId);
      uint256 value = roundUp
        ? Valuation.assetValueInUsdcRoundedUp(asset.holdings, price, expo, asset.decimals, usdcDecimals)
        : Valuation.assetValueInUsdc(asset.holdings, price, expo, asset.decimals, usdcDecimals);
      quotes[i] = Quote({price: price, expo: expo, value: value});
      nav += value;
    }
  }

  /// How much of the asset at `sellIndex` a rebalance sells: the smaller of its excess over its
  /// target and the buy side's shortfall, converted to token units at the oracle price.
  function _rebalanceSellAmount(
    uint256 nav,
    Quote[] memory quotes,
    uint256 sellIndex,
    uint256 buyIndex
  ) internal view returns (uint256 sellAmount) {
    Asset storage sell = assets[sellIndex];

    // A retired asset may always be sold down; any other only once its excess reaches the
    // threshold, so the fund does not trade on every small price move.
    uint256 sellTarget = (nav * sell.weightBps) / BPS;
    uint256 excess = quotes[sellIndex].value > sellTarget ? quotes[sellIndex].value - sellTarget : 0;
    uint256 thresholdValue = (nav * rebalanceThresholdBps) / BPS;
    if (excess == 0 || (sell.weightBps != 0 && excess < thresholdValue)) revert DriftBelowThreshold();

    uint256 buyTarget = (nav * assets[buyIndex].weightBps) / BPS;
    uint256 shortfall = buyTarget > quotes[buyIndex].value ? buyTarget - quotes[buyIndex].value : 0;
    if (shortfall == 0) revert NotUnderweight();

    sellAmount = Valuation.usdcToAssetAmount(
      Math.min(excess, shortfall),
      quotes[sellIndex].price,
      quotes[sellIndex].expo,
      sell.decimals,
      usdcDecimals
    );
    if (sellAmount == 0) revert DriftBelowThreshold();
    if (sellAmount > sell.holdings) revert InsufficientHoldings();
  }

  /// A positive, fresh price with a confidence interval no wider than `MAX_CONFIDENCE_BPS`.
  function _loadPrice(bytes32 priceId) internal view returns (uint256 price, int32 expo) {
    PythStructs.Price memory reading = pyth.getPriceUnsafe(priceId);
    if (reading.price <= 0) revert NegativePrice();
    if (block.timestamp > reading.publishTime + MAX_PRICE_AGE_SECONDS) revert StalePriceFeed();
    price = uint256(int256(reading.price));
    if (uint256(reading.conf) * BPS > price * MAX_CONFIDENCE_BPS) revert OracleConfidenceTooWide();
    expo = reading.expo;
  }

  /// Swap USDC for `token` through the registered router, and return what actually moved,
  /// measured on the fund's own balances rather than taken from the router's return value.
  function _buy(
    IERC20Metadata token,
    uint256 usdcIn,
    uint256 minimumOut
  ) internal returns (uint256 received, uint256 spent) {
    uint256 tokenBefore = token.balanceOf(address(this));
    uint256 usdcBefore = usdc.balanceOf(address(this));
    usdc.forceApprove(address(swapRouter), usdcIn);
    swapRouter.swapUsdcForAsset(address(token), usdcIn, minimumOut);
    usdc.forceApprove(address(swapRouter), 0);
    received = token.balanceOf(address(this)) - tokenBefore;
    spent = usdcBefore - usdc.balanceOf(address(this));
  }

  /// Swap `token` for USDC through the registered router, and return what actually moved.
  function _sell(
    IERC20Metadata token,
    uint256 amountIn,
    uint256 minimumUsdc
  ) internal returns (uint256 sold, uint256 usdcReceived) {
    uint256 tokenBefore = token.balanceOf(address(this));
    uint256 usdcBefore = usdc.balanceOf(address(this));
    token.forceApprove(address(swapRouter), amountIn);
    swapRouter.swapAssetForUsdc(address(token), amountIn, minimumUsdc);
    token.forceApprove(address(swapRouter), 0);
    sold = tokenBefore - token.balanceOf(address(this));
    usdcReceived = usdc.balanceOf(address(this)) - usdcBefore;
  }
}
