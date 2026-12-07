// SPDX-License-Identifier: MIT
pragma solidity ^0.8.28;

import {IPyth} from "@pythnetwork/pyth-sdk-solidity/IPyth.sol";

/// @title AssetRegistry
/// @notice The curator's list of tokens a fund may hold, each bound to its official Pyth price
/// feed. The curator (Victor) deploys one registry and is its only writer. A manager can add only
/// tokens approved here, and the price feed comes from here rather than from the manager, so a
/// manager cannot list a token they mint themselves or pair a real token with a feed they control.
contract AssetRegistry {
  /// The curator, fixed at deployment.
  address public immutable curator;

  /// The Pyth contract on this chain. Every approved feed is read from it.
  IPyth public immutable pyth;

  /// The Pyth price feed ID for each approved token. Zero means not approved.
  mapping(address token => bytes32 priceId) public priceIdOf;

  event AssetApproved(address indexed token, bytes32 priceId);

  error NotCurator();
  error AlreadyApproved();
  error ZeroPriceId();

  constructor(IPyth pyth_) {
    curator = msg.sender;
    pyth = pyth_;
  }

  /// @notice Approve a token and bind it to its official Pyth feed. Curator only. An approval is
  /// permanent: there is no function to change a token's feed or revoke it.
  function approveAsset(address token, bytes32 priceId) external {
    if (msg.sender != curator) revert NotCurator();
    if (priceId == bytes32(0)) revert ZeroPriceId();
    if (priceIdOf[token] != bytes32(0)) revert AlreadyApproved();
    priceIdOf[token] = priceId;
    emit AssetApproved(token, priceId);
  }
}
