# Mesh check

## When to use

A `.blend` file in this project must be checked, or its mesh faults fixed, before it goes into Studio.

## When not to use

The model is already in Studio, or a new model has to be made.

## Before you start

- Ask which `.blend` file is meant if more than one could be. It must be inside the project.
- Find out if the person wants the faults fixed or only listed. If they didn't say, only list them.

## Steps

1. Run `mesh.inspect` on the file, through this skill.
2. Read `faults`. For what a fault means, read `knowledge/mesh-faults.md`.
3. Read `not_inspected` on each object, and the warnings. They say what nobody has checked.
4. If the person wants fixes, follow `workflows/fix-and-recheck.md`.

## What to hand back

Each fault with its object, what you fixed, and what is left. Name anything that wasn't inspected.

## Done when

- The last `mesh.inspect` ran after the last change to the file.
- Every fault it lists is fixed, or the person has been told about it.
- You never say the model is fine in Studio. This skill doesn't look there.
