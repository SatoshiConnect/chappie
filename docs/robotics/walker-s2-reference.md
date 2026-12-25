# Walker S2 reference integration (Phase 1)

Source: https://github.com/UBTECH-Robot/WalkerS2-Model

## Purpose
Use the published Walker S2 EDU robot description as a **reference**, without replacing CHAPPIE's existing robot body or assuming the source contains proprietary control policies.

## Source licensing
The upstream repository includes an OpenAtom Open Hardware License. Preserve upstream license, notices, and attribution when copying or modifying assets. Review obligations before redistributing modified assets. This integration does not vendor the upstream meshes or descriptions yet.

## Reproducible acquisition
```sh
git clone https://github.com/UBTECH-Robot/WalkerS2-Model.git external/WalkerS2-Model
```

Record the upstream commit SHA with `git -C external/WalkerS2-Model rev-parse HEAD` before using it for simulation. Do not commit the clone into CHAPPIE until licensing and repository size have been reviewed.

## Phase 1 acceptance gates
1. Inventory URDF/Xacro, meshes, joint names, limits, inertial properties and available sensor definitions; report missing fields rather than guessing.
2. Identify exact Walker S2 variant (EDU gripper vs dexterous hand); do not mix their joint counts or parameters.
3. Validate mesh references, units, coordinate frames, tree connectivity, mass > 0, positive-definite inertia, and joint-limit consistency.
4. Convert URDF to MJCF using a documented, reproducible pipeline; retain original upstream files unchanged.
5. Load in MuJoCo with gravity and contacts; run passive drop, static pose, and commanded single-joint tests. Record warnings and numerical instability.
6. Add CHAPPIE control adapters only after the reference model passes the above tests.

## Verified model specification
The static inventory, derived actuator mapping and MuJoCo conversion comparison for the gripper variant are in [walker-s2-model-spec.md](walker-s2-model-spec.md). Regenerate them with `tools/robotics/model_spec.py`.

## Scope boundary
Not included: BrainNet weights, proprietary firmware, trained locomotion policies, or a claim that Walker S2 is mechanically identical to CHAPPIE.
