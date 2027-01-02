use super::*;

mod protected;
pub(crate) use protected::*;
mod dispatch;
pub(super) use dispatch::*;
mod tree;
use tree::*;
mod read;
use read::*;
mod encoding;
pub(super) use encoding::*;
mod history;
pub(super) use history::*;
mod edit;
use edit::*;
mod documents;
use documents::*;
mod search;
use search::*;

#[cfg(test)]
mod folder_listing_tests;

#[cfg(test)]
mod read_and_edit_tests;

#[cfg(test)]
mod security_tests;

#[cfg(test)]
mod shell_history_tests;

#[cfg(test)]
mod edit_encoding_tests;

#[cfg(test)]
mod document_tests;
