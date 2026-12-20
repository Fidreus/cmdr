//! What a grant starts with, before the person changes anything.

use crate::identity::IdentityLevel;
use crate::limits::GrantLimits;
use crate::places::{Allowance, BroadPlaces, GrantPlaces, HomeRow, LentFolder};

/// The dialog's starting choice for an agent at `level`, cut to what `limits` allow.
///
/// A strong (`App`) agent starts with every row ticked and contents on. Every weaker level (`CommandLine`, and
/// `Unknown`: an unsigned or ad hoc agent may hold a grant, with these defaults) starts with Home only, every lent
/// row unticked, and contents off: a program that can pose as an agent gets nothing Cmdr lends until a person ticks
/// it. With `DisableAgentGrantDefaults` every row starts unticked for everyone.
pub fn defaults(level: IdentityLevel, limits: &GrantLimits) -> Allowance {
    if limits.defaults_disabled {
        return Allowance::nothing();
    }
    let raw = match level {
        IdentityLevel::App => Allowance {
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
        IdentityLevel::CommandLine | IdentityLevel::Unknown => Allowance {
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
        let start = defaults(IdentityLevel::App, &GrantLimits::default());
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
        for level in [IdentityLevel::CommandLine, IdentityLevel::Unknown] {
            let start = defaults(level, &GrantLimits::default());
            assert_eq!(
                *broad(&start),
                BroadPlaces {
                    home: HomeRow::On { lent: BTreeSet::new() },
                    ..BroadPlaces::NONE
                }
            );
            assert!(!start.contents, "{level:?}");
        }
    }

    #[test]
    fn disabled_defaults_start_every_row_unticked_for_everyone() {
        let limits = GrantLimits {
            defaults_disabled: true,
            ..GrantLimits::default()
        };
        for level in [IdentityLevel::App, IdentityLevel::CommandLine, IdentityLevel::Unknown] {
            assert_eq!(defaults(level, &limits), Allowance::nothing());
        }
    }

    #[test]
    fn the_defaults_are_cut_to_the_allowed_rows_and_to_contents_policy() {
        let limits = GrantLimits {
            allowed_rows: Some([RowToken::Home, RowToken::Downloads].into()),
            contents_disabled: true,
            ..GrantLimits::default()
        };
        let start = defaults(IdentityLevel::App, &limits);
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
