// Chappie model selection policy prototype.
// This file uses Rattle's Rust dialect. It is intentionally pure: it does not
// call providers, access the network, or execute tools.

#[derive(Clone, Copy)]
pub enum PrivacyMode {
    AnyProvider,
    LocalOnly,
}

#[derive(Clone, Copy)]
pub struct ModelOffer {
    pub provider_cost_microusd_per_1k_tokens: u64,
    pub capability: u8,
    pub is_local: bool,
    pub available: bool,
}

#[derive(Clone, Copy)]
pub struct RequestPolicy {
    pub max_cost_microusd_per_1k_tokens: u64,
    pub min_capability: u8,
    pub privacy: PrivacyMode,
}

pub fn is_eligible(policy: &RequestPolicy, model: &ModelOffer) -> bool {
    if !model.available {
        return false;
    }

    if model.capability < policy.min_capability {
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

// Select the lowest-priced offer that satisfies the capability and privacy
// policy. If prices tie, prefer the offer with higher capability. If all
// candidates are ineligible, return None instead of silently using another
// provider. Local-only mode never returns a hosted offer.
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
