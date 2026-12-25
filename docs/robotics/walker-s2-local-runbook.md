# Walker S2 local simulation runbook (macOS Apple Silicon)

This runbook prepares a *local* reproducible check. GitHub commits alone do not execute it on the user's Mac.

## Prerequisites
- Python 3.10+ and git installed.
- Review the upstream OpenAtom hardware license and repository notices before redistributing assets.
- The source repository is a **reference robot**, not CHAPPIE's own morphology.

## Commands
```sh
git clone https://github.com/SatoshiConnect/chappie.git
cd chappie
git fetch origin feat/walker-s2-reference
git switch feat/walker-s2-reference
git clone https://github.com/UBTECH-Robot/WalkerS2-Model.git external/WalkerS2-Model
git -C external/WalkerS2-Model rev-parse HEAD
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install mujoco
find external/WalkerS2-Model -type f \( -name '*.urdf' -o -name '*.xacro' \)
```

Choose a **real .urdf file** from the inventory. Xacro needs expansion through ROS tooling first. Do not invent a path or mix EDU variants.

```sh
python3 tools/robotics/urdf_preflight.py /absolute/path/to/robot.urdf
python3 tools/robotics/mujoco_smoke.py /absolute/path/to/robot.urdf --steps 1000 --report artifacts/walker-s2-smoke.json
```

Structured inventory and MuJoCo comparison (see [walker-s2-model-spec.md](walker-s2-model-spec.md)):

```sh
python3 tools/robotics/model_spec.py /absolute/path/to/robot.urdf --urdf-import --report artifacts/walker-s2-model-spec.json
```

## Interpretation and limitations
- A static preflight PASS does not verify package:// mesh resolution, connected-component reachability, mimic joints, actuators, or realistic dynamics.
- MuJoCo's URDF importer may require resolving package:// mesh references, correcting paths, or building a separate MJCF scene with ground and contacts.
- A smoke-test PASS only means MuJoCo loaded and stepped the model without detected non-finite qpos/qvel. It does not mean the robot can stand or walk.
- Keep upstream model files untouched; write conversion fixes to separate, version-controlled adapter files.
- Capture exact upstream commit, selected variant, model path, tool versions, stderr/warnings, and report JSON.
- If the URDF fails, record the exact error and stop. Do not fabricate missing physical parameters.

## Next acceptance gates
1. Joint and actuator inventory; compare expected names/limits to imported model.
2. Ground-plane contact and gravity test with meaningful initial pose.
3. Single-joint commanded movement within limits.
4. Static pose stability and controlled perturbation tests.
5. Only then integrate CHAPPIE motion-controller adapter.

## Phase 4 joint control

Closed-loop joint control (Rust crate `tools/robotics/control-rs`), the
fixed-base derived models (`actuate_urdf.py --actuator motor|position --fixed-base`),
the joint benchmark and the validated skill flow are documented in
[phase4-joint-control.md](phase4-joint-control.md). The benchmark is a
joint-isolation bench (fixed base, gravity/contacts off), not a balance test.

## Phase 5 balance and standing

Whole-body standing and balance on the free-base Walker S2 scene is documented
in [phase5-balance.md](phase5-balance.md). Build the standing scene with
`python3 tools/robotics/standing_scene.py <walker_s2.urdf> --output chappie-standing.xml`,
then run `chappie-balance --scene chappie-standing.xml --report report.json --scenario all`.
Set `CHAPPIE_STANDING_SCENE` to the scene path so the Rust `walker_*` tests run
instead of skipping. This is a simulation result only; no physical robot is
commanded.
