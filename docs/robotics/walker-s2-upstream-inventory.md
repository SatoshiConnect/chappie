# Walker S2 source inventory (verified against upstream README)

Upstream: https://github.com/UBTECH-Robot/WalkerS2-Model
Checked: 2026-12-25. **The upstream README describes the Walker S2 EDU Explorer model, not necessarily the industrial Walker S2 configuration.**

## Documented variants and paths
- `walker_s2_v1_world_description/urdf/`: ROS package robot description (exact filename must be discovered).
- `walker_s2_with_gripper_urdf/walker_s2.urdf`: gripper-equipped variant.
- `walker_s2_urdf_with_hand3/walker_s2.urdf`: third-generation dexterous-hand variant.
- `Collected_WalkerS2/s2_v1.usd`: USD scene for Isaac Sim / Omniverse.

The repository README says the descriptions include links, joints, joint constraints, mass and inertia. These are source-model properties, **not independently validated measurements**.

## Priority order for CHAPPIE
1. Use `walker_s2_with_gripper_urdf/walker_s2.urdf` for initial import; a gripper is simpler to test than a dexterous hand.
2. Capture the exact upstream commit and preserve all license notices.
3. Inventory mesh URI formats, package dependencies, transmissions, mimic joints, root link, and actuators.
4. Run static preflight; classify failures as model issues vs validator limitations.
5. Resolve package:// mesh paths in a **separate working copy**, not the original source.
6. Attempt MuJoCo import and record the actual error output. Add a ground plane and physically meaningful initial pose before judging gravity/standing.
7. Compare the hand3 variant only after gripper baseline is reproducible.

## Source license warning
The upstream LICENSE header states OpenAtom Open Hardware License 'Version 0.4.3', while English clause 1.1 states 'Version1.0'. Treat this as a textual discrepancy requiring review before redistribution; do not silently select a version.

## Evidence status
The README and LICENSE were read through the connected GitHub repository. Actual URDF contents, mesh integrity, conversion, dynamics and test results have **not** been verified here.
