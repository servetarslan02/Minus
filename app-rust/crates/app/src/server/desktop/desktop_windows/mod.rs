//! `desktop_native.rs` içindeki araçların Windows çağrıları.
use super::*;

use crate::server::agent_mcp_bridge::{FileHome, open_explorer_window_windows, parse_key_combo_vks, resolve_safe_mcp_output_path, win_native::{self, WinInfo}, MCP_IMAGE_SEQ};

use std::time::Instant;

use windows::core::{w, BOOL, HSTRING};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};

use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};

use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};

use windows::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY};

use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

use windows::Win32::UI::Input::KeyboardAndMouse::*;

use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, ShellExecuteW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING};

use windows::Win32::UI::WindowsAndMessaging::*;

mod state;
use state::*;
mod ops;
pub(in crate::server) use ops::*;
mod screen;
use screen::*;
mod window_list;
use window_list::*;
mod inspect;
use inspect::*;
mod mouse;
use mouse::*;
mod keyboard;
use keyboard::*;
mod apps;
use apps::*;

#[cfg(test)]
mod tests;
