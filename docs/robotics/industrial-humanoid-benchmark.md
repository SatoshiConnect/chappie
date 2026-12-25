# CHAPPIE industrial humanoid benchmark: AGIBOT + Walker S2

## Two complementary reference tracks

**AGIBOT G2: operational task benchmark.** Use publicly documented industrial demonstrations as examples of task classes, not as proof of reproducible performance. Do not copy unsupported throughput claims into CHAPPIE acceptance criteria.

**UBTECH Walker S2 EDU: mechanical simulation reference.** See [walker-s2-reference.md](walker-s2-reference.md). Its geometry and joints are a separate robot configuration; never silently substitute Walker S2 morphology for CHAPPIE.

## Task benchmark (robot-agnostic)

Start with a tabletop pick-and-place cell using simulated objects and a fixed work envelope. Do not require walking until arm control, collisions and contact stability pass.

For each trial, log:
- task ID, robot model, model version/commit, random seed, physics timestep
- initial object pose and target pose, allowed tolerances, trial duration
- grasp success, placement success, collision events, drops, time to completion
- joint-limit violations, actuator saturation, solver warnings, energy estimate if available

**Success definition:** an object is grasped, moved to the target region, released and remains stable for a configurable dwell interval without a forbidden collision. Define thresholds before running tests; never retrofit them to observed results.

Report number of trials, success rate with numerator/denominator, median and 95th-percentile completion time, and failure categories. Keep simulation and hardware results separate.

## Implementation sequence
1. Audit current CHAPPIE simulator interfaces, existing robot models, and test harness.
2. Fetch Walker S2 upstream at a pinned SHA; inventory assets and check license obligations.
3. Run static URDF validation; convert to MJCF and execute gravity/contact/joint tests.
4. Build a generic task schema and event logger independent of robot brand.
5. Implement a deterministic pick-and-place baseline and randomized test cases.
6. Add perception and learned policies only after the baseline is reproducible.
7. Evaluate robustness under controlled changes to mass, friction, sensor noise and latency.

## Explicit non-goals
No claim that AGIBOT's proprietary G2 software, model weights or factory dataset are available. No robot-hardware control, purchasing, or automated external deployment. No invented production-performance targets.
