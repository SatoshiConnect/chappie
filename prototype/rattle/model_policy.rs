// Chappie model selection policy prototype.
// This file uses Rattle's Rust dialect. It is intentionally pure: it does not
// call providers, access the network, or execute tools.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivacyMode {
    AnyProvider,
    LocalOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelOffer {
    pub provider_cost_microusd_per_1k_tokens: u64,
    pub capability: u8,
    pub is_local: bool,
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestPolicy {
    pub max_cost_microusd_per_1k_tokens: u64,
    pub min_capability: u8,
    pub privacy: PrivacyMode,
}

pub fn is_eligible(policy: &RequestPolicy, model: &ModelOffer) -> bool {
    if !model.available || model.capability < policy.min_capability {
        return false;
    }

    match policy.privacy {
        PrivacyMode::AnyProvider => {
            model.provider_cost_microusd_per_1k_tokens
                <= policy.max_cost_microusd_per_1k_tokens
        }
        PrivacyMode::LocalOnly => model.is_local,
    }
}

// Select the lowest-priced eligible offer. When prices tie, prefer higher
// capability. If all candidates are ineligible, return None. Local-only mode
// never returns a hosted offer and no policy is relaxed silently.
pub fn choose_model(policy: &RequestPolicy, models: &Vec<ModelOffer>) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut index: usize = 0;

    while index < models.len() {
        let candidate = &models[index];
        if is_eligible(policy, candidate) {
            match best {
                None => best = Some(index),
                Some(previous_index) => {
                    let previous = &models[previous_index];
                    if candidate.provider_cost_microusd_per_1k_tokens
                        < previous.provider_cost_microusd_per_1k_tokens
                        || (candidate.provider_cost_microusd_per_1k_tokens
                            == previous.provider_cost_microusd_per_1k_tokens
                            && candidate.capability > previous.capability)
                    {
                        best = Some(index);
                    }
                }
            }
        }
        index += 1;
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(cost: u64, capability: u8, is_local: bool, available: bool) -> ModelOffer {
        ModelOffer {
            provider_cost_microusd_per_1k_tokens: cost,
            capability,
            is_local,
            available,
        }
    }

    fn policy(max_cost: u64, min_capability: u8, privacy: PrivacyMode) -> RequestPolicy {
        RequestPolicy {
            max_cost_microusd_per_1k_tokens: max_cost,
            min_capability,
            privacy,
        }
    }

    #[test]
    fn chooses_lowest_price_that_meets_quality() {
        let models = vec![
            offer(90, 9, false, true),
            offer(20, 6, false, true),
            offer(40, 8, false, true),
            offer(10, 9, false, false),
        ];
        assert_eq!(
            choose_model(&policy(100, 7, PrivacyMode::AnyProvider), &models),
            Some(2)
        );
    }

    #[test]
    fn accepts_exact_budget_boundary() {
        let models = vec![offer(25, 7, false, true)];
        assert_eq!(
            choose_model(&policy(25, 7, PrivacyMode::AnyProvider), &models),
            Some(0)
        );
    }

    #[test]
    fn refuses_to_exceed_budget_or_minimum_capability() {
        let models = vec![offer(26, 9, false, true), offer(10, 6, false, true)];
        assert_eq!(
            choose_model(&policy(25, 7, PrivacyMode::AnyProvider), &models),
            None
        );
    }

    #[test]
    fn local_only_never_selects_hosted_model() {
        let models = vec![offer(0, 9, false, true), offer(0, 7, true, true)];
        assert_eq!(
            choose_model(&policy(0, 6, PrivacyMode::LocalOnly), &models),
            Some(1)
        );
    }

    #[test]
    fn price_tie_prefers_higher_capability() {
        let models = vec![offer(20, 7, false, true), offer(20, 8, false, true)];
        assert_eq!(
            choose_model(&policy(25, 6, PrivacyMode::AnyProvider), &models),
            Some(1)
        );
    }

    #[test]
    fn no_eligible_model_returns_none() {
        let models = vec![offer(10, 8, false, false)];
        assert_eq!(
            choose_model(&policy(100, 6, PrivacyMode::AnyProvider), &models),
            None
        );
    }
}
