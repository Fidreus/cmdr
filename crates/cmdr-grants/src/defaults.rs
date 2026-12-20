//! What a grant starts with, before the person changes anything.

use crate::identity::IdentityClass;
use crate::limits::GrantLimits;
use crate::places::{Allowance, BroadPlaces, GrantPlaces, HomeRow, LentFolder};

/// The dialog's starting choice for an agent of `class`, cut to what `limits` allow.
///
/// Keyed on the same strength the caps use (`AgentKey::class`), so a weak identity gets weak defaults whatever its
/// level (a Windows Authenticode app is an `Executable` key: weak). A strong agent starts with every row ticked and
/// contents on. Every weak one (`CommandLine`, and `Unknown`: an unsigned or ad hoc agent may hold a grant) starts with Home only, every lent
/// row unticked, and contents off: a program that can pose as an agent gets nothing Cmdr lends until a person ticks
/// it. With `DisableAgentGrantDefaults` every row starts unticked for everyone.
pub fn defaults(class: IdentityClass, limits: &GrantLimits) -> Allowance {
    if limits.defaults_disabled {
        return Allowance::nothing();
    }
    let raw = match class {
        IdentityClass::Strong => Allowance {
            places: GrantPlaces::Broad {
                places: BroadPlaces {
                    home: HomeRow::On {
                        lent: LentFolder::ALL.into_iter().collect(),
                    },
                    external_drives: true,
                    network_shares: true,
                    saved_servers: true,
                    devices: true,
                },
            },
            contents: true,
        },
        IdentityClass::Weak => Allowance {
            places: GrantPlaces::Broad {
                places: BroadPlaces {
                    home: HomeRow::On {
                        lent: Default::default(),
                    },
                    ..BroadPlaces::NONE
                },
            },
            contents: false,
        },
    };
    limits.clamp(&raw)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::places::RowToken;

    fn broad(allowance: &Allowance) -> &BroadPlaces {
        match &allowance.places {
            GrantPlaces::Broad { places } => places,
            GrantPlaces::Picked { .. } => panic!("defaults are rows"),
        }
    }

    #[test]
    fn a_strong_agent_starts_with_every_row_and_contents() {
        let start = defaults(IdentityClass::Strong, &GrantLimits::default());
        let rows = broad(&start);
        assert_eq!(
            rows.home,
            HomeRow::On {
                lent: LentFolder::ALL.into_iter().collect()
            }
        );
        assert!(rows.external_drives && rows.network_shares && rows.saved_servers && rows.devices);
        assert!(start.contents);
    }

    #[test]
    fn a_weak_agent_starts_with_home_alone_and_no_contents() {
        {
            let class = IdentityClass::Weak;
            let start = defaults(class, &GrantLimits::default());
            assert_eq!(
                *broad(&start),
                BroadPlaces {
                    home: HomeRow::On { lent: BTreeSet::new() },
                    ..BroadPlaces::NONE
                }
            );
            assert!(!start.contents, "{class:?}");
        }
    }

    #[test]
    fn defaults_follow_the_class_the_caps_use_not_the_level() {
        use crate::identity::{AgentKey, IdentityLevel, KeyBy};
        let windows_app = AgentKey {
            level: IdentityLevel::App,
            by: KeyBy::Executable {
                path: "C:\\test\\agent.exe".into(),
                signer: Some("Test Signer".into()),
            },
        };
        let start = defaults(windows_app.class(), &GrantLimits::default());
        assert_eq!(
            start,
            defaults(IdentityClass::Weak, &GrantLimits::default()),
            "weak whatever the level"
        );
        assert!(!start.contents);
    }

    #[test]
    fn disabled_defaults_start_every_row_unticked_for_everyone() {
        let limits = GrantLimits {
            defaults_disabled: true,
            ..GrantLimits::default()
        };
        for class in [IdentityClass::Strong, IdentityClass::Weak] {
            assert_eq!(defaults(class, &limits), Allowance::nothing());
        }
    }

    #[test]
    fn the_defaults_are_cut_to_the_allowed_rows_and_to_contents_policy() {
        let limits = GrantLimits {
            allowed_rows: Some([RowToken::Home, RowToken::Downloads].into()),
            contents_disabled: true,
            ..GrantLimits::default()
        };
        let start = defaults(IdentityClass::Strong, &limits);
        assert_eq!(
            *broad(&start),
            BroadPlaces {
                home: HomeRow::On {
                    lent: [LentFolder::Downloads].into()
                },
                ..BroadPlaces::NONE
            }
        );
        assert!(!start.contents);
    }
}
