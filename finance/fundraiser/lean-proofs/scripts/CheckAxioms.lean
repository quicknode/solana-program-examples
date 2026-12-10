import Lean
import Fundraiser

/-!
Fails unless every declaration in the `Fundraiser` namespace depends only on Lean's three
standard axioms (`propext`, `Classical.choice`, `Quot.sound`). A `sorry` shows up here as the
axiom `sorryAx`, so this also proves there is none.

Run with `lake env lean scripts/CheckAxioms.lean`.
-/

open Lean Elab Command in
elab "#check_axioms" : command => do
  let env ← getEnv
  let allowed := [``propext, ``Classical.choice, ``Quot.sound]
  let mut bad : Array (Name × Name) := #[]
  let mut count : Nat := 0
  for (name, _) in env.constants.toList do
    if (`Fundraiser).isPrefixOf name && !name.isInternal then
      count := count + 1
      for ax in ← liftCoreM (collectAxioms name) do
        unless allowed.contains ax do bad := bad.push (name, ax)
  if bad.isEmpty then
    logInfo m!"{count} declarations checked: only propext, Classical.choice and Quot.sound"
  else
    throwError m!"non-standard axioms: {bad}"

#check_axioms
