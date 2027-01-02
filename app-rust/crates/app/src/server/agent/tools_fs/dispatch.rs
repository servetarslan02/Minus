//! Dosya araçlarını adına göre çalıştırır.

mod file_read;
mod file_edit;
mod file_browse;
use file_read::*;
use file_edit::*;
use file_browse::*;
use minus_core::tool_names as tool;
use super::*;

/// `read_file` bir görsel açtığında sonucunun başı; sohbet görselin kendisini modele buna bakarak ekler.
pub(in super::super) const IMAGE_OPENED: &str = "Görsel dosyası yüklendi (";

pub(in super::super) fn try_exec_fs_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    try_exec_fs_tool_with_sid(state, None, name, args)
}

pub(in super::super) fn try_exec_fs_tool_with_sid(
    state: &AppState,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> Option<String> {
    let out = match name {
        tool::READ_FILE => return read_file_tool(state, sid, args),
        tool::EDIT_FILE => return edit_file_tool(state, sid, args),
        tool::SEARCH_FILES | "search_files_content" => search_files_tool(state, sid, args),
        tool::FIND_FILES => return find_files_tool(state, sid, name, args),
        tool::WRITE_FILE => return write_file_tool(state, sid, args),
        tool::LIST_DIRECTORY => return list_directory_tool(state, sid, args),
        "directory_tree" => return directory_tree_tool(state, sid, args),
        _ => return None,
    };
    Some(out)
}
