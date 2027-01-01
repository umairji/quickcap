use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::events::ScreenRect;

/// RAII guard that releases the Windows single-instance named mutex when dropped.
pub struct MutexGuard {
    #[cfg(windows)]
    handle: Option<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
impl Drop for MutexGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
}

/// Enables Per-Monitor V2 DPI awareness so physical monitor capture pixels match UI coordinates.
pub fn enable_per_monitor_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        if let Err(err) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        {
            tracing::debug!("SetProcessDpiAwarenessContext returned: {err}");
        }
    }
}

/// Acquires a named system mutex. Returns `None` if another instance already owns it.
pub fn acquire_single_instance_mutex(name: &str) -> Option<MutexGuard> {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        let wide_name = HSTRING::from(name);
        match CreateMutexW(None, false, &wide_name) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(MutexGuard {
                    handle: Some(handle),
                })
            }
            Err(err) => {
                tracing::warn!("CreateMutexW failed: {err}; proceeding without lock");
                Some(MutexGuard { handle: None })
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Some(MutexGuard {})
    }
}

/// Returns the visible bounding box of the foreground window using DWM extended frame bounds
/// to strip invisible Windows 10/11 drop-shadow margins.
pub fn get_foreground_window_rect() -> Option<ScreenRect> {
    #[cfg(windows)]
    unsafe {
        use core::ffi::c_void;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect};

        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }

        let mut rect = RECT::default();
        let dwm_result = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        );

        if dwm_result.is_err() && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }

        let width = (rect.right - rect.left).max(0) as u32;
        let height = (rect.bottom - rect.top).max(0) as u32;
        if width == 0 || height == 0 {
            return None;
        }

        Some(ScreenRect {
            x: rect.left,
            y: rect.top,
            width,
            height,
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns current mouse cursor position in physical screen coordinates.
pub fn get_cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns the primary monitor work area (excluding taskbar) in physical pixels.
pub fn get_primary_work_area() -> ScreenRect {
    #[cfg(windows)]
    unsafe {
        use core::ffi::c_void;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SystemParametersInfoW, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };

        let mut rect = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            return ScreenRect {
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left).max(1) as u32,
                height: (rect.bottom - rect.top).max(1) as u32,
            };
        }
        ScreenRect {
            x: 0,
            y: 0,
            width: GetSystemMetrics(SM_CXSCREEN).max(1) as u32,
            height: GetSystemMetrics(SM_CYSCREEN).max(1) as u32,
        }
    }
    #[cfg(not(windows))]
    {
        ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        }
    }
}

/// Excludes a window handle from desktop capture via `WDA_EXCLUDEFROMCAPTURE`.
pub fn exclude_window_from_capture(hwnd: isize) -> Result<()> {
    #[cfg(windows)]
    unsafe {
        use core::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };

        SetWindowDisplayAffinity(HWND(hwnd as *mut c_void), WDA_EXCLUDEFROMCAPTURE)?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Ok(())
    }
}

/// Stable, unique title for the invisible 1x1 DWM-visible root host viewport.
pub const ROOT_WINDOW_TITLE: &str = "QuickCapRootHost";

/// Locates the root host window by title, applies stealth tool-window extended styles
/// (`WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`), makes it fully
/// invisible via `SetLayeredWindowAttributes(LWA_ALPHA, 0)` and `WDA_EXCLUDEFROMCAPTURE`,
/// and returns its raw `HWND` value so background threads can wake its Win32 message loop.
pub fn configure_root_host_window(title: &str) -> Option<isize> {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW,
            SetWindowPos, GWL_EXSTYLE, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        };

        let wide_title = HSTRING::from(title);
        let hwnd = FindWindowW(None, &wide_title).ok()?;
        if hwnd.0.is_null() {
            return None;
        }

        let hwnd_raw = hwnd.0 as isize;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let stealth_bits =
            (WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0)
                as isize;
        let new_ex_style = (ex_style | stealth_bits) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex_style);
        if let Err(err) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) {
            tracing::debug!("SetLayeredWindowAttributes on root host returned: {err}");
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );

        if let Err(err) = exclude_window_from_capture(hwnd_raw) {
            tracing::debug!(
                "SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE) on root host returned: {err}"
            );
        }

        Some(hwnd_raw)
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        None
    }
}

/// Invalidates the host window client rect and posts a harmless `WM_NULL` message so Windows
/// immediately schedules `WM_PAINT` / `RedrawRequested` and wakes `winit`'s `GetMessageW` loop.
pub fn wake_window_message_loop(hwnd_raw: isize) -> bool {
    #[cfg(windows)]
    {
        if hwnd_raw == 0 {
            return false;
        }
        unsafe {
            use core::ffi::c_void;
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            use windows::Win32::Graphics::Gdi::InvalidateRect;
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NULL};

            let hwnd = HWND(hwnd_raw as *mut c_void);
            let _ = InvalidateRect(hwnd, None, false);
            PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0)).is_ok()
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd_raw;
        false
    }
}

/// Finds a top-level window by exact title and applies `WDA_EXCLUDEFROMCAPTURE` plus optional
/// click-through / tool-window extended styles.
pub fn configure_overlay_window_by_title(
    title: &str,
    exclude_capture: bool,
    click_through: bool,
    no_activate: bool,
) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowLongW, SetWindowLongW, GWL_EXSTYLE, WS_EX_LAYERED,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        };

        let wide_title = HSTRING::from(title);
        let Ok(hwnd) = FindWindowW(None, &wide_title) else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }

        if exclude_capture {
            let _ = exclude_window_from_capture(hwnd.0 as isize);
        }

        let mut ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        ex_style |= WS_EX_TOOLWINDOW.0 as i32;
        if no_activate {
            ex_style |= WS_EX_NOACTIVATE.0 as i32;
        }
        if click_through {
            ex_style |= (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as i32;
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style);
        true
    }
    #[cfg(not(windows))]
    {
        let _ = (title, exclude_capture, click_through, no_activate);
        false
    }
}

/// Registers or removes QuickCap from Windows HKCU Run startup registry key.
pub fn set_start_with_windows(enabled: bool, exe_path: &Path) -> Result<()> {
    #[cfg(windows)]
    unsafe {
        use anyhow::Context;
        use windows::core::{w, HSTRING};
        use windows::Win32::System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_SET_VALUE, REG_SZ,
        };

        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_SET_VALUE,
            &mut key,
        );
        if status.is_err() {
            return Err(anyhow::anyhow!(
                "Failed to open HKCU Run registry key: {status:?}"
            ));
        }

        let value_name = w!("QuickCap");
        let res = if enabled {
            let quoted = format!("\"{}\"", exe_path.display());
            let wide: Vec<u16> = HSTRING::from(quoted)
                .as_wide()
                .iter()
                .copied()
                .chain([0])
                .collect();
            let byte_len = wide.len() * std::mem::size_of::<u16>();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, byte_len);
            RegSetValueExW(key, value_name, 0, REG_SZ, Some(bytes))
        } else {
            let _ = RegDeleteValueW(key, value_name);
            windows::Win32::Foundation::ERROR_SUCCESS
        };

        let _ = RegCloseKey(key);
        if res != windows::Win32::Foundation::ERROR_SUCCESS {
            return Err(anyhow::anyhow!(
                "Failed to update startup registry value: {res:?}"
            ))
            .context("Registry write failed");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, exe_path);
        Ok(())
    }
}

/// Checks whether QuickCap is currently registered in HKCU Run.
pub fn is_start_with_windows_enabled() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        };

        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_READ,
            &mut key,
        )
        .is_err()
        {
            return false;
        }
        let mut size = 0u32;
        let status = RegQueryValueExW(key, w!("QuickCap"), None, None, None, Some(&mut size));
        let _ = RegCloseKey(key);
        status == windows::Win32::Foundation::ERROR_SUCCESS && size > 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Opens a native folder picker dialog on Windows.
pub fn pick_folder(initial: Option<&Path>) -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = initial {
            dialog = dialog.set_directory(dir);
        }
        dialog.pick_folder()
    }
    #[cfg(not(windows))]
    {
        let _ = initial;
        None
    }
}

/// Opens a native Save File dialog on Windows for exporting PNG/JPEG/WebP screenshots.
pub fn save_image_dialog(initial_dir: &Path, default_name: &str) -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        rfd::FileDialog::new()
            .set_directory(initial_dir)
            .set_file_name(default_name)
            .add_filter("PNG Image", &["png"])
            .add_filter("JPEG Image", &["jpg", "jpeg"])
            .add_filter("WebP Image", &["webp"])
            .save_file()
    }
    #[cfg(not(windows))]
    {
        let _ = (initial_dir, default_name);
        None
    }
}

/// Formats the raw `explorer.exe` `/select,"<path>"` argument so spaces in paths are preserved.
#[cfg(any(windows, test))]
pub fn format_explorer_select_arg(path: &Path) -> String {
    let normalized = path.display().to_string().replace('/', "\\");
    format!("/select,\"{normalized}\"")
}

/// Returns the non-empty parent directory for a file path, if present.
fn resolve_parent_folder(path: &Path) -> Option<PathBuf> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

fn open_folder_now(path: &Path) {
    let _ = std::fs::create_dir_all(path);

    #[cfg(windows)]
    {
        use std::process::{Command, Stdio};

        if let Err(err) = Command::new("explorer.exe")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            tracing::warn!(
                "Failed to launch explorer.exe for {}: {err}",
                path.display()
            );
        }
    }

    #[cfg(not(windows))]
    {
        if let Err(err) = open::that_detached(path) {
            tracing::warn!("Failed to open folder {}: {err}", path.display());
        }
    }
}

/// Opens a folder in the OS file manager on a detached background thread so the UI never blocks.
pub fn open_folder_detached(path: PathBuf) {
    if let Err(err) = std::thread::Builder::new()
        .name("quickcap-shell-open".into())
        .spawn(move || open_folder_now(&path))
    {
        tracing::warn!("Failed to spawn quickcap-shell-open thread: {err}");
    }
}

/// Reveals a file in Windows Explorer (or falls back to its parent folder) on a detached thread.
pub fn reveal_file_in_explorer_detached(path: PathBuf) {
    if let Err(err) = std::thread::Builder::new()
        .name("quickcap-shell-open".into())
        .spawn(move || {
            if path.exists() {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    use std::process::{Command, Stdio};

                    let raw = format_explorer_select_arg(&path);
                    if let Err(err) = Command::new("explorer.exe")
                        .raw_arg(raw)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        tracing::warn!(
                            "Failed to reveal {} in explorer.exe: {err}",
                            path.display()
                        );
                    }
                    return;
                }

                #[cfg(not(windows))]
                {
                    if let Some(parent) = resolve_parent_folder(&path) {
                        open_folder_now(&parent);
                    }
                    return;
                }
            }

            if let Some(parent) = resolve_parent_folder(&path) {
                open_folder_now(&parent);
            }
        })
    {
        tracing::warn!("Failed to spawn quickcap-shell-open thread: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_select_arg_quotes_paths_with_spaces_and_normalizes_slashes() {
        let win_path = Path::new(r"C:\Users\Test User\Pictures\QuickCap\shot 1.png");
        assert_eq!(
            format_explorer_select_arg(win_path),
            r#"/select,"C:\Users\Test User\Pictures\QuickCap\shot 1.png""#
        );

        let mixed_path = Path::new("C:/Users/Test/QuickCap/cap.png");
        assert_eq!(
            format_explorer_select_arg(mixed_path),
            r#"/select,"C:\Users\Test\QuickCap\cap.png""#
        );
    }

    #[test]
    fn resolve_parent_folder_skips_empty_parent() {
        assert_eq!(resolve_parent_folder(Path::new("capture.png")), None);
        assert_eq!(
            resolve_parent_folder(Path::new("captures/capture.png")),
            Some(PathBuf::from("captures"))
        );
    }

    #[test]
    fn wake_window_message_loop_handles_null_hwnd() {
        assert!(!wake_window_message_loop(0));
    }
}
