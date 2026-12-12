//! Windows: no Quick Look panel (a preview handler is a later addition).

pub(crate) use super::unsupported::{
    QuickLookState, apply_saved_limit, close, forget_copies, init_state, open, set_path, set_size_limit_mb,
};
