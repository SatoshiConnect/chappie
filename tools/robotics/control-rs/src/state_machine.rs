//! Motion state machine. Only the transitions listed in `transition` are legal.

use crate::error::ControlError;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionState {
    Idle,
    Holding,
    Moving,
    Stopping,
    EmergencyStopped,
    Fault,
}

impl MotionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            MotionState::Idle => "idle",
            MotionState::Holding => "holding",
            MotionState::Moving => "moving",
            MotionState::Stopping => "stopping",
            MotionState::EmergencyStopped => "emergency_stopped",
            MotionState::Fault => "fault",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    HoldRequested,
    MoveStarted,
    MoveCompleted,
    StopRequested,
    EStop,
    Fault,
    Reset,
}

impl Event {
    pub fn as_str(&self) -> &'static str {
        match self {
            Event::HoldRequested => "hold_requested",
            Event::MoveStarted => "move_started",
            Event::MoveCompleted => "move_completed",
            Event::StopRequested => "stop_requested",
            Event::EStop => "e_stop",
            Event::Fault => "fault",
            Event::Reset => "reset",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MotionStateMachine {
    state: MotionState,
    pub history: Vec<MotionState>,
}

impl Default for MotionStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionStateMachine {
    pub fn new() -> Self {
        Self {
            state: MotionState::Idle,
            history: vec![MotionState::Idle],
        }
    }

    pub fn state(&self) -> MotionState {
        self.state
    }

    pub fn transition(&mut self, event: Event) -> Result<MotionState, ControlError> {
        use Event as E;
        use MotionState as S;
        let next = match (self.state, event) {
            (S::EmergencyStopped, E::Reset) | (S::Fault, E::Reset) => S::Idle,
            (_, E::EStop) => S::EmergencyStopped,
            (S::EmergencyStopped, _) | (S::Fault, _) => {
                return Err(ControlError::InvalidState {
                    state: self.state.as_str().into(),
                    event: event.as_str().into(),
                });
            }
            (_, E::Fault) => S::Fault,
            (S::Idle, E::HoldRequested) => S::Holding,
            (S::Idle, E::MoveStarted) => S::Moving,
            (S::Holding, E::HoldRequested) => S::Holding,
            (S::Holding, E::MoveStarted) => S::Moving,
            (S::Holding, E::StopRequested) | (S::Moving, E::StopRequested) => S::Stopping,
            (S::Holding, E::MoveCompleted) => S::Holding,
            (S::Moving, E::MoveCompleted) | (S::Moving, E::HoldRequested) => S::Holding,
            (S::Moving, E::MoveStarted) => S::Moving,
            (S::Stopping, E::HoldRequested) | (S::Stopping, E::MoveCompleted) => S::Holding,
            (S::Idle, E::StopRequested) => S::Stopping,
            (S::Stopping, E::StopRequested) => S::Stopping,
            (S::Idle | S::Holding | S::Moving | S::Stopping, E::Reset) => S::Idle,
            (S::Stopping, E::MoveStarted) => {
                return Err(ControlError::InvalidState {
                    state: self.state.as_str().into(),
                    event: event.as_str().into(),
                });
            }
            _ => {
                return Err(ControlError::InvalidState {
                    state: self.state.as_str().into(),
                    event: event.as_str().into(),
                });
            }
        };
        self.state = next;
        self.history.push(next);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_motion_sequence() {
        let mut sm = MotionStateMachine::new();
        assert_eq!(sm.state(), MotionState::Idle);
        assert_eq!(sm.transition(Event::HoldRequested).unwrap(), MotionState::Holding);
        assert_eq!(sm.transition(Event::MoveStarted).unwrap(), MotionState::Moving);
        assert_eq!(sm.transition(Event::MoveCompleted).unwrap(), MotionState::Holding);
        assert_eq!(sm.transition(Event::StopRequested).unwrap(), MotionState::Stopping);
        assert_eq!(sm.transition(Event::MoveCompleted).unwrap(), MotionState::Holding);
    }

    #[test]
    fn estop_requires_reset() {
        let mut sm = MotionStateMachine::new();
        sm.transition(Event::MoveStarted).unwrap();
        assert_eq!(sm.transition(Event::EStop).unwrap(), MotionState::EmergencyStopped);
        assert!(sm.transition(Event::MoveStarted).is_err());
        assert!(sm.transition(Event::HoldRequested).is_err());
        assert_eq!(sm.transition(Event::Reset).unwrap(), MotionState::Idle);
        assert_eq!(sm.transition(Event::MoveStarted).unwrap(), MotionState::Moving);
    }

    #[test]
    fn fault_requires_reset() {
        let mut sm = MotionStateMachine::new();
        assert_eq!(sm.transition(Event::Fault).unwrap(), MotionState::Fault);
        assert!(sm.transition(Event::Reset).is_ok());
        assert!(sm.transition(Event::MoveCompleted).is_err());
    }
}
