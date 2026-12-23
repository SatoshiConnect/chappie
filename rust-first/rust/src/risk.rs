//! Risk tiers for local control actions.
//!
//! Every allowed action still requires explicit interactive user approval.
//! The tier tells the user and local callers how much impact the action has.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskTier {
    /// Visible, reversible launch or navigation.
    Low,
    /// Reads local data.
    Medium,
    /// Writes a file or runs an allowlisted command.
    High,
}

impl RiskTier {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskTier::Low => "LOW",
            RiskTier::Medium => "MEDIUM",
            RiskTier::High => "HIGH",
        }
    }
}

/// Risk tier for an allowlisted action. Unknown actions have no tier.
pub fn risk_tier(action: &str) -> Option<RiskTier> {
    match action {
        "open_app" | "open_url" => Some(RiskTier::Low),
        "read_file" | "list_directory" => Some(RiskTier::Medium),
        "write_file" | "run_command" => Some(RiskTier::High),
        _ => None,
    }
}

pub fn risk_tier_name(action: &str) -> Option<&'static str> {
    risk_tier(action).map(RiskTier::as_str)
}
