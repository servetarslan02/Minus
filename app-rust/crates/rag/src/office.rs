//! Excel (`calamine`) ve PowerPoint (`zip` + `quick-xml`) dosyalarının metni.

use crate::extractors::{attribute, guarded, push_reference, read_document, Package};

use calamine::{Data, Dimensions, ExcelDateTime, Reader, SheetType, SheetVisible, Xls, Xlsb, Xlsx};

use quick_xml::events::Event;

use std::{
    collections::{BTreeSet, HashMap},
    io::Cursor,
    path::Path,
    time::{Duration, Instant},
};

mod sheets;
pub use sheets::*;
mod cells;
use cells::*;
mod slides;
pub use slides::*;

#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
