//! Whether the AI service is set up: the pure decision, from plain facts.
//!
//! ❌ It names nothing else of the chat. `from_app` hands the answer in and the whole chat reads `from_app`, so an import
//! of the chat's here closes a circle (`module-cycles`).

use serde::Serialize;

/// Whether a send could reach a model, as far as SETUP goes. The rail warns on every variant
/// but `Ready`, and its Send button says why it's disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ProviderReadiness {
    Ready,
    /// The AI provider is "off" (its default), or not one we recognize.
    Off,
    /// Cloud is picked and its provider needs an API key, but none is stored.
    CloudNeedsKey,
    /// Cloud is picked with no endpoint (a custom provider left blank).
    CloudNeedsEndpoint,
    /// Local is picked and its model isn't downloaded yet (or is still downloading).
    LocalNotSetUp,
    /// Local is picked, the model is there, and its server won't serve a request: stopped, or its
    /// last start didn't work. An unloaded model isn't this: the request loads it.
    LocalNotRunning,
}

/// The live facts [`provider_readiness`] decides from, as plain values so the decision is
/// testable without an app.
#[derive(Debug, Clone, Copy)]
pub struct ProviderFacts<'a> {
    pub provider: &'a str,
    pub cloud_requires_key: bool,
    pub cloud_key_set: bool,
    pub cloud_endpoint_set: bool,
    pub local_model_installed: bool,
    /// Running, loading, or unloaded to save memory (the request loads it): none is a setup gap.
    /// Only a Stop or a failed start isn't (`ai::on_demand::LocalServerState::serves_requests`).
    pub local_server_up: bool,
}

/// The pure decision. Mirrors `ai::manager::resolve_backend`'s setup checks, minus consent and
/// policy (`slot_status.rs` says why), plus the local model's install state, which the backend
/// resolution reads only as "is there a port".
pub fn provider_readiness(facts: ProviderFacts<'_>) -> ProviderReadiness {
    match facts.provider {
        "cloud" if facts.cloud_requires_key && !facts.cloud_key_set => ProviderReadiness::CloudNeedsKey,
        "cloud" if !facts.cloud_endpoint_set => ProviderReadiness::CloudNeedsEndpoint,
        "cloud" => ProviderReadiness::Ready,
        "local" if !facts.local_model_installed => ProviderReadiness::LocalNotSetUp,
        "local" if !facts.local_server_up => ProviderReadiness::LocalNotRunning,
        "local" => ProviderReadiness::Ready,
        _ => ProviderReadiness::Off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(provider: &str) -> ProviderFacts<'_> {
        ProviderFacts {
            provider,
            cloud_requires_key: true,
            cloud_key_set: true,
            cloud_endpoint_set: true,
            local_model_installed: true,
            local_server_up: true,
        }
    }

    #[test]
    fn off_and_unknown_providers_read_as_off() {
        assert_eq!(provider_readiness(facts("off")), ProviderReadiness::Off);
        assert_eq!(provider_readiness(facts("carrier-pigeon")), ProviderReadiness::Off);
    }

    #[test]
    fn a_cloud_provider_needs_its_key_only_when_it_asks_for_one() {
        let no_key = ProviderFacts {
            cloud_key_set: false,
            ..facts("cloud")
        };
        assert_eq!(provider_readiness(no_key), ProviderReadiness::CloudNeedsKey);
        // Ollama, LM Studio, and custom endpoints run keyless.
        let keyless = ProviderFacts {
            cloud_requires_key: false,
            ..no_key
        };
        assert_eq!(provider_readiness(keyless), ProviderReadiness::Ready);
        let no_endpoint = ProviderFacts {
            cloud_endpoint_set: false,
            ..keyless
        };
        assert_eq!(provider_readiness(no_endpoint), ProviderReadiness::CloudNeedsEndpoint);
    }

    #[test]
    fn local_needs_its_model_then_its_server_and_a_starting_server_counts_as_up() {
        let missing = ProviderFacts {
            local_model_installed: false,
            local_server_up: false,
            ..facts("local")
        };
        assert_eq!(provider_readiness(missing), ProviderReadiness::LocalNotSetUp);
        let stopped = ProviderFacts {
            local_model_installed: true,
            ..missing
        };
        assert_eq!(provider_readiness(stopped), ProviderReadiness::LocalNotRunning);
        assert_eq!(provider_readiness(facts("local")), ProviderReadiness::Ready);
    }

    #[test]
    fn the_cloud_facts_never_decide_a_local_slot() {
        let local_without_key = ProviderFacts {
            cloud_key_set: false,
            cloud_endpoint_set: false,
            ..facts("local")
        };
        assert_eq!(provider_readiness(local_without_key), ProviderReadiness::Ready);
    }
}
