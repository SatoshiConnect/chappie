# Walker S2 gripper model specification (verified)

Source URDF: `walker_s2_with_gripper_urdf/walker_s2.urdf` from
[UBTECH-Robot/WalkerS2-Model](https://github.com/UBTECH-Robot/WalkerS2-Model)
(master tarball fetched 2026-12-25, sha256 `d42746d66cc423fbcba61df5e27ab6095b4d9220ad99103408248b4a43f88d14`).
Upstream files stay unchanged; the derived MJCF is written separately.

The repeatable pipeline is `tools/robotics/model_spec.py` (format
`chappie.urdf.model_spec/v1`). It parses the URDF with the standard library,
reuses `urdf_preflight.check`, and can compare the result with a MuJoCo-loaded
model (`--urdf-import`, `--mjcf`). The generated report for the gripper variant
is committed at `artifacts/robotics/walker-s2-gripper.model_spec.json`.

## Static inventory (measured by the parser)

| Item | Value |
|---|---|
| Links / joints | 40 / 39 |
| Joint types | 28 revolute, 4 prismatic, 6 fixed, 1 floating |
| Floating base | `world_joint`: `world` → `base_link` |
| DOF (q / v) | 39 / 38 |
| Total mass | 20.8926834 kg (sum of URDF inertial masses) |
| Mesh references | 74 local references, 0 missing (case-sensitive check), 0 package URIs |
| Axis, limits, effort, velocity | explicit on every movable joint (28 revolute + 4 prismatic) |
| Mimic joints | none |
| Derived actuators | 32 (one position actuator per revolute/prismatic joint) |

Zero-mass links: `world` (geometry-free root frame, allowed) plus
`torso_link`, `L_wrist_roll_link_geom_1`, `L_gripper_base_link`,
`R_gripper_base_link`. The last four are child links of fixed joints and are
reported as static preflight issues by `urdf_preflight.py`. No mass was
invented for them.

## MuJoCo conversion behaviour (measured)

MuJoCo 3.12.0 (local, macOS) and 4.2.0 (GitHub Actions) agree on the numbers below.

| Model | nbody | njnt | nq | nv | nu | consistent |
|---|---|---|---|---|---|---|
| Source URDF import | 34 | 33 | 39 | 38 | 0 | yes |
| Derived MJCF (`actuate_urdf.py --kp 1.0`) | 34 | 33 | 39 | 38 | 32 | yes |

- **Fixed joints are fused.** All 6 fixed-joint child links merge into their
  parent body: `torso_link`, `head_yaw_link`, `head_pitch_link`,
  `L_wrist_roll_link_geom_1`, `L_gripper_base_link`, `R_gripper_base_link`.
  Mass is preserved inside the parent, e.g. `waist_pitch_link` becomes
  2.045565 kg = 1.5699 + 0.225945 + 0.24972 kg. The model total stays
  20.8926834 kg.
- **Joint mapping matches.** `floating` → `free`, `revolute` → `hinge`,
  `prismatic` → `slide`, `fixed` → dropped. Compared against the loaded model:
  0 missing joints, 0 joint-type mismatches, 0 axis mismatches, 0 limit
  mismatches, 0 mass mismatches, 0 count mismatches.
- **Actuators.** A URDF import has `nu = 0`. The derived MJCF adds 32
  `position` actuators named `chappie_pos_<index>`, each with `joint` equal to
  its hinge/slide joint name (28 revolute + 4 prismatic). `nu` = 32 matches the
  32 derived joints. `kp = 1.0` is a wiring-test gain, not a tuned controller.
- **Mesh paths.** The derived MJCF must be written beside the source `meshes/`
  directory, because the saved model keeps relative `meshes/*.STL` references.
  Writing it to another directory fails to load.
- **Step test.** CI loads and steps the source URDF for 1000 steps and the
  derived MJCF for 100 steps at `dt = 0.002 s`: finite state, no warnings.
  This is a load/step test only; balance, ground contact, limits under load and
  locomotion are **not** validated.

## Other upstream variants (static parse only, not imported here)

| Variant | Links | Joints | Types | DOF q / v | Mass kg | Static preflight |
|---|---|---|---|---|---|---|
| `walker_s2_with_gripper_urdf` | 40 | 39 | 1 floating, 28 revolute, 4 prismatic, 6 fixed | 39 / 38 | 20.8927 | issues: 4 zero-mass fixed children |
| `walker_s2_urdf_with_hand3` | 63 | 62 | 1 floating, 50 revolute, 11 fixed | 57 / 56 | 21.2551 | issues: 10 zero-mass links |
| `walker_s2_v1_world_description` | 35 | 34 | 30 revolute, 4 fixed | 30 / 30 | 69.0882 | PASS (mesh URIs are `package://`, unresolved) |

Do not mix variants. The hand3 variant has a different joint count and a
different mass; the v1 world description has no floating base and uses
`package://` mesh URIs.

## Commands

```sh
# Static specification only (stdlib)
python3 tools/robotics/model_spec.py /path/to/walker_s2_with_gripper_urdf/walker_s2.urdf

# Load the derived MJCF and compare URDF vs MuJoCo
python3 tools/robotics/actuate_urdf.py /path/to/walker_s2_with_gripper_urdf/walker_s2.urdf \
  --output /path/to/walker_s2_with_gripper_urdf/chappie-actuated.xml --kp 1.0
python3 tools/robotics/model_spec.py /path/to/walker_s2_with_gripper_urdf/walker_s2.urdf \
  --urdf-import --mjcf /path/to/walker_s2_with_gripper_urdf/chappie-actuated.xml \
  --report artifacts/robotics/walker-s2-gripper.model_spec.json
```

CI runs this in `.github/workflows/walker-s2-smoke.yml`; the report is uploaded
as a workflow artifact.

## Limitations

- Numbers come from the published URDF and the MuJoCo loader, not from a
  physical Walker S2. Torque, friction, damping, rotor inertia and
  self-collision contact data are not part of the source URDF.
- The static preflight issues for zero-mass fixed children are reported, not
  fixed: editing the upstream asset is out of scope.
- Inertia tensors are recorded as written in the URDF; the tool does not test
  whether they are physically plausible.
- Mesh geometry itself is not checked beyond path existence.
- Balance, contact stability and walking are not tested.
