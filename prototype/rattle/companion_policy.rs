// Chappie companion memory and tool-permission policies.
// Rattle Rust dialect. This module has no storage, network, or side effects.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserDecision {
    Pending,
    Approved,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryAction {
    AskUser,
    Store,
    DoNotStore,
}

pub fn decide_memory(decision: UserDecision) -> MemoryAction {
    match decision {
        UserDecision::Pending => MemoryAction::AskUser,
        UserDecision::Approved => MemoryAction::Store,
        UserDecision::Rejected => MemoryAction::DoNotStore,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolAction {
    Denied,
    AskForConfirmation,
    Allowed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolRequest {
    pub tool_enabled: bool,
    pub consequential: bool,
    pub user_confirmed: bool,
}

pub fn decide_tool(request: &ToolRequest) -> ToolAction {
    if !request.tool_enabled {
        return ToolAction::Denied;
    }

    if request.consequential && !request.user_confirmed {
        return ToolAction::AskForConfirmation;
    }

    ToolAction::Allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_memory_is_not_saved_automatically() {
        assert_eq!(decide_memory(UserDecision::Pending), MemoryAction::AskUser);
    }

    #[test]
    fn approved_memory_can_be_saved() {
        assert_eq!(decide_memory(UserDecision::Approved), MemoryAction::Store);
    }

    #[test]
    fn rejected_memory_is_not_saved() {
        assert_eq!(decide_memory(UserDecision::Rejected), MemoryAction::DoNotStore);
    }

    #[test]
    fn disabled_tool_is_denied_even_if_confirmed() {
        let request = ToolRequest {
            tool_enabled: false,
            consequential: true,
            user_confirmed: true,
        };
        assert_eq!(decide_tool(&request), ToolAction::Denied);
    }

    #[test]
    fn consequential_tool_requires_confirmation() {
        let request = ToolRequest {
            tool_enabled: true,
            consequential: true,
            user_confirmed: false,
        };
        assert_eq!(decide_tool(&request), ToolAction::AskForConfirmation);
    }

    #[test]
    fn confirmed_consequential_tool_is_allowed() {
        let request = ToolRequest {
            tool_enabled: true,
            consequential: true,
            user_confirmed: true,
        };
        assert_eq!(decide_tool(&request), ToolAction::Allowed);
    }

    #[test]
    fn enabled_nonconsequential_tool_is_allowed() {
        let request = ToolRequest {
            tool_enabled: true,
            consequential: false,
            user_confirmed: false,
        };
        assert_eq!(decide_tool(&request), ToolAction::Allowed);
    }
}
