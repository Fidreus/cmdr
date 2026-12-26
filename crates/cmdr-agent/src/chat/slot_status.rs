//! What the rail knows about the slot BEFORE anything is sent: whether a provider is set up at
//! all, and what every model call of a new chat costs at minimum.
//!
//! - **Readiness** is setup only: off, a cloud provider missing its key or endpoint, a local
//!   model not downloaded or not running. Cloud consent is the rail's gate's question and a
//!   managed refusal is the send's, so neither is answered here.
//! - **The baseline** is the prefix every call carries (system prompt, tool declarations,
//!   `CMDR.md`) plus the memory notes a new chat's first turn carries, against the budget the
//!   next send would resolve (`context::fresh_thread_tokens`). It's the
//!   honest floor of the gauge: no call of this chat can cost less.
//!
//! The pure decision is [`provider_readiness`]; [`slot_status`] gathers the live facts.

use serde::Serialize;

pub use super::provider_readiness::{ProviderFacts, ProviderReadiness, provider_readiness};

use super::session::{provider_and_model, resolve_prompt_budget};
use crate::from_app::from_app;
use crate::llm::types::{AgentUsage, ProviderTag};

/// The slot as the rail sees it before a send.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SlotStatus {
    pub readiness: ProviderReadiness,
    /// The provider and model the next send would meter under, and whether that model has a
    /// price, so a chat with nothing metered yet can say "free", "about $0", or "cost unknown"
    /// honestly. `None` while AI is off: there is nothing to price.
    pub next_call: Option<NextCallPricing>,
    /// What every call of a new chat costs at minimum. `None` when no budget resolves (AI is
    /// off, or a local window under the floor, which the send refuses on its own).
    pub baseline: Option<BaselineUsage>,
}

#[derive(Debug, Clone, Copy, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NextCallPricing {
    pub provider: ProviderTag,
    pub priced: bool,
}

/// The prefix's estimated size against the budget the next send resolves. Both are `chars/4`
/// estimates, like every other gauge figure.
#[derive(Debug, Clone, Copy, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BaselineUsage {
    pub estimated_tokens: u32,
    pub budget_tokens: u32,
}

/// Gather the live facts and answer for the rail. Reads the same settings and the same prefix
/// parts a send would, at the moment it's asked; the rail re-asks when any of them may have moved.
pub fn slot_status() -> SlotStatus {
    let readiness = if (from_app().fake_active)() {
        ProviderReadiness::Ready
    } else {
        (from_app().ai.readiness)()
    };
    if readiness == ProviderReadiness::Off {
        return SlotStatus {
            readiness,
            next_call: None,
            baseline: None,
        };
    }

    let (provider, model) = if (from_app().fake_active)() {
        (ProviderTag::Local, "fake".to_string())
    } else {
        provider_and_model((from_app().settings.model)().as_deref())
    };
    let priced = crate::pricing::price_call(provider, &model, AgentUsage::default()).priced;
    let baseline = resolve_prompt_budget(provider, &model)
        .ok()
        .map(|budget| BaselineUsage {
            estimated_tokens: u32::try_from(super::runtime::baseline_prompt_tokens(budget)).unwrap_or(u32::MAX),
            budget_tokens: u32::try_from(budget).unwrap_or(u32::MAX),
        });
    SlotStatus {
        readiness,
        next_call: Some(NextCallPricing { provider, priced }),
        baseline,
    }
}
