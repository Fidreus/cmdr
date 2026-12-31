//! Copy, move, and compress between every pair of drive types, plus trash and delete on each,
//! through the engine and the real drive code. No GUI, no app.
//!
//! - `drives.rs`: one entry per drive type: how to get one, and what it can't do, with the reason.
//! - `tree.rs`: the small tree every cell carries, and what it reads as afterwards.
//! - `cell.rs`: what one cell does, under its time limit.
//! - `stopped.rs`: a pause, a cancel, a rollback, and an undo, and what each owes afterwards.
//! - `door.rs`: what holds an operation still at a known place for those.
//! - Here: which cells exist. The list of drive types below makes the enum AND the cells, so a
//!   type that's in the list is in every pair.
//!
//! Every cell is a test of its own, and its path says what it is:
//! `transfer_table::every_landing::copies::from::smb::to::local`. The plain runs come in two sizes:
//! `every_landing` (copy and move, each type within itself and to and from the local disk) and
//! `nightly` (everything else). The others are in `paused`, `canceled`, `rolled_back`, and `undone`,
//! every pair in each; a landing takes the ones between the local disk and a phone or SMB. How a drive type joins, how to run a cell, and why it lives in
//! this crate: `DETAILS.md` § "The transfer table".

mod cell;
mod door;
mod drives;
mod stopped;
mod tree;

/// The tests of one row: `$op` from `$From` to each listed type. A type under `docker` needs its
/// container up, and so does every cell of a row whose source does.
macro_rules! row {
    ($run:ident $op:ident $From:ident; here: $(($here:ident $Here:ident))*; docker: $(($docker:ident $Docker:ident))*) => {
        $(
            #[test]
            fn $here() {
                $crate::transfer_table::cell::run_pair(
                    $crate::transfer_table::cell::Run::$run,
                    $crate::transfer_table::cell::PairOp::$op,
                    $crate::transfer_table::DriveType::$From,
                    $crate::transfer_table::DriveType::$Here,
                );
            }
        )*
        $(
            #[test]
            #[ignore = "the transfer table: a landing's slice runs in `rust-integration-tests`, all of it in `transfer-table`"]
            fn $docker() {
                $crate::transfer_table::cell::run_pair(
                    $crate::transfer_table::cell::Run::$run,
                    $crate::transfer_table::cell::PairOp::$op,
                    $crate::transfer_table::DriveType::$From,
                    $crate::transfer_table::DriveType::$Docker,
                );
            }
        )*
    };
}

/// A landing's rows for `$op`: from the local disk to every type, and from every other type to the
/// local disk and to itself.
macro_rules! slice {
    ($op:ident; here: $(($here:ident $Here:ident))*; docker: $(($docker:ident $Docker:ident))*) => {
        pub(super) mod from {
            mod local {
                mod to {
                    row!(Plain $op Local; here: (local Local) $(($here $Here))*; docker: $(($docker $Docker))*);
                }
            }
            $(mod $here { mod to { row!(Plain $op $Here; here: (local Local) ($here $Here); docker: ); } })*
            $(mod $docker { mod to { row!(Plain $op $Docker; here: ; docker: (local Local) ($docker $Docker)); } })*
        }
    };
}

/// `$op` between every two DIFFERENT types of the list. Each step takes one type off the front as
/// the source, and the ones already taken plus the ones still to come are where it goes.
macro_rules! between_different {
    ($op:ident [$($done:tt)*] []) => {};
    ($op:ident [$($done:tt)*] [($from:ident $From:ident) $($rest:tt)*]) => {
        mod $from { mod to { row!(Plain $op $From; here: ; docker: $($done)* $($rest)*); } }
        between_different!($op [$($done)* ($from $From)] [$($rest)*]);
    };
}

/// `$op`, going as `$run` says, from every type to every type, itself included.
macro_rules! every_pair {
    ($run:ident $op:ident $all:tt; $(($from:ident $From:ident))*) => {
        $(every_pair!(@row $run $op $from $From $all);)*
    };
    (@row $run:ident $op:ident $from:ident $From:ident [$($all:tt)*]) => {
        mod $from { mod to { row!($run $op $From; here: ; docker: $($all)*); } }
    };
}

/// Every operation between every two types, with `$run` happening to it.
macro_rules! every_pair_going {
    ($run:ident; $($types:tt)*) => {
        mod copies { mod from { every_pair!($run Copy [$($types)*]; $($types)*); } }
        mod moves { mod from { every_pair!($run Move [$($types)*]; $($types)*); } }
        mod compresses { mod from { every_pair!($run Compress [$($types)*]; $($types)*); } }
    };
}

/// `$op` on one drive of each type.
macro_rules! every_type {
    ($op:ident; $(($name:ident $Type:ident))*) => {
        $(
            #[test]
            #[ignore = "the transfer table: `transfer-table` runs it"]
            fn $name() {
                $crate::transfer_table::cell::run_on_one(
                    $crate::transfer_table::cell::OneDriveOp::$op,
                    $crate::transfer_table::DriveType::$Type,
                );
            }
        )*
    };
}

/// The whole table, from the list of drive types: `here` needs nothing but this computer, `docker`
/// a fixture stack. The local disk is written apart because every other type meets it on every
/// landing.
macro_rules! transfer_table {
    (here: $(($here:ident $Here:ident))*; docker: $(($docker:ident $Docker:ident))*) => {
        /// A drive type with an entry in the table (`drives.rs`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum DriveType {
            Local,
            $($Here,)*
            $($Docker,)*
        }

        impl DriveType {
            /// Every one of them, which is every one with cells.
            const ALL: &[Self] = &[Self::Local, $(Self::$Here,)* $(Self::$Docker,)*];
        }

        mod every_landing {
            mod copies { slice!(Copy; here: $(($here $Here))*; docker: $(($docker $Docker))*); }
            mod moves { slice!(Move; here: $(($here $Here))*; docker: $(($docker $Docker))*); }
        }

        mod nightly {
            mod copies { mod from { between_different!(Copy [] [$(($here $Here))* $(($docker $Docker))*]); } }
            mod moves { mod from { between_different!(Move [] [$(($here $Here))* $(($docker $Docker))*]); } }
            mod compresses {
                mod from {
                    every_pair!(
                        Plain Compress [(local Local) $(($here $Here))* $(($docker $Docker))*];
                        (local Local) $(($here $Here))* $(($docker $Docker))*
                    );
                }
            }
            mod deletes { mod on { every_type!(Delete; (local Local) $(($here $Here))* $(($docker $Docker))*); } }
            mod trashes { mod on { every_type!(Trash; (local Local) $(($here $Here))* $(($docker $Docker))*); } }
        }

        mod paused { every_pair_going!(Paused; (local Local) $(($here $Here))* $(($docker $Docker))*); }
        mod canceled { every_pair_going!(Canceled; (local Local) $(($here $Here))* $(($docker $Docker))*); }
        mod rolled_back { every_pair_going!(RolledBack; (local Local) $(($here $Here))* $(($docker $Docker))*); }
        mod undone { every_pair_going!(Undone; (local Local) $(($here $Here))* $(($docker $Docker))*); }
    };
}

transfer_table! {
    here: (mtp Mtp) (adb Adb);
    docker: (smb Smb) (sftp Sftp) (webdav Webdav) (s3 S3) (nfs Nfs)
}
