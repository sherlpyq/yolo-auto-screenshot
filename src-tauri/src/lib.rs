use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{HWND, RECT, BOOL, TRUE, FALSE, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, EnumWindows, IsWindowVisible, GetClassNameW, GetWindowTextW, MSG, WM_HOTKEY, GetMessageW
};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::Graphics::Gdi::{
    GetDC, ReleaseDC, CreateCompatibleDC, CreateCompatibleBitmap, SelectObject,
    BitBlt, GetDIBits, DeleteDC, DeleteObject, SRCCOPY, DIB_RGB_COLORS,
    BITMAPINFO, BITMAPINFOHEADER, HDC
};

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdcblt: HDC, nflags: u32) -> BOOL;
}

#[derive(serde::Serialize, Clone)]
struct WindowInfo {
    class_name: String,
    title: String,
}

struct AppState {
    is_running: Arc<AtomicBool>,
    output_dir: Mutex<String>,
    class_name: Mutex<String>,
    interval_ms: Mutex<u64>,
    hotkey_key: Arc<Mutex<u32>>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<WindowInfo>);
    if IsWindowVisible(hwnd).as_bool() {
        let mut class_buf = [0u16; 512];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            let mut title_buf = [0u16; 512];
            let title_len = GetWindowTextW(hwnd, &mut title_buf);
            let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
            if !class_name.is_empty() {
                list.push(WindowInfo { class_name, title });
            }
        }
    }
    TRUE
}

fn get_windows() -> Vec<WindowInfo> {
    let mut list = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_windows_proc), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

struct TargetWindowFinder {
    class_name: String,
    found_hwnd: HWND,
}

unsafe extern "system" fn find_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let finder = &mut *(lparam.0 as *mut TargetWindowFinder);
    if IsWindowVisible(hwnd).as_bool() {
        let mut class_buf = [0u16; 512];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if class_name == finder.class_name {
                let mut rect = RECT::default();
                if GetClientRect(hwnd, &mut rect).is_ok() {
                    let w = rect.right - rect.left;
                    let h = rect.bottom - rect.top;
                    if w > 0 && h > 0 {
                        finder.found_hwnd = hwnd;
                        return FALSE;
                    }
                }
            }
        }
    }
    TRUE
}

fn find_target_window(class_name: &str) -> HWND {
    let mut finder = TargetWindowFinder {
        class_name: class_name.to_string(),
        found_hwnd: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(Some(find_window_proc), LPARAM(&mut finder as *mut _ as isize));
    }
    finder.found_hwnd
}

fn capture_window(class_name: &str) -> Result<(Vec<u8>, u32, u32), String> {
    unsafe {
        let hwnd = find_target_window(class_name);
        if hwnd.0.is_null() {
            return Err("Window not found or invalid size".to_string());
        }
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect).map_err(|e| e.to_string())?;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return Err("Invalid window size".to_string());
        }
        let hdc_window = GetDC(hwnd);
        if hdc_window.0.is_null() {
            return Err("Failed to get window DC".to_string());
        }
        let hdc_mem = CreateCompatibleDC(hdc_window);
        if hdc_mem.0.is_null() {
            ReleaseDC(hwnd, hdc_window);
            return Err("Failed to create compatible DC".to_string());
        }
        let hbitmap = CreateCompatibleBitmap(hdc_window, width, height);
        if hbitmap.0.is_null() {
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(hwnd, hdc_window);
            return Err("Failed to create compatible bitmap".to_string());
        }
        let old_obj = SelectObject(hdc_mem, hbitmap);
        let print_ok = PrintWindow(hwnd, hdc_mem, 2);
        if !print_ok.as_bool() {
            let _ = BitBlt(hdc_mem, 0, 0, width, height, hdc_window, 0, 0, SRCCOPY);
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: Default::default(),
        };
        let mut buffer = vec![0u8; (width * height * 4) as usize];
        let got_bits = GetDIBits(
            hdc_window,
            hbitmap,
            0,
            height as u32,
            Some(buffer.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS
        );
        SelectObject(hdc_mem, old_obj);
        let _ = DeleteObject(hbitmap);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(hwnd, hdc_window);
        if got_bits == 0 {
            return Err("Failed to get bitmap bits".to_string());
        }
        let mut rgb_buffer = vec![0u8; (width * height * 3) as usize];
        for i in 0..(width * height) as usize {
            let bgra_idx = i * 4;
            let rgb_idx = i * 3;
            rgb_buffer[rgb_idx] = buffer[bgra_idx + 2];
            rgb_buffer[rgb_idx + 1] = buffer[bgra_idx + 1];
            rgb_buffer[rgb_idx + 2] = buffer[bgra_idx];
        }
        Ok((rgb_buffer, width as u32, height as u32))
    }
}

fn save_screenshot(rgb_buffer: &[u8], width: u32, height: u32, output_dir: &str) -> Result<String, String> {
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
    let filename = format!("screenshot_{}.png", timestamp);
    let path = std::path::Path::new(output_dir).join(filename);
    let res = image::save_buffer(
        &path,
        rgb_buffer,
        width,
        height,
        image::ExtendedColorType::Rgb8
    );
    match res {
        Ok(_) => Ok(path.to_string_lossy().to_string()),
        Err(e) => Err(e.to_string())
    }
}

fn toggle_screenshot_session(state: &Arc<AppState>, app_handle: &AppHandle) -> bool {
    let was_running = state.is_running.load(Ordering::Relaxed);
    if was_running {
        state.is_running.store(false, Ordering::Relaxed);
        let _ = app_handle.emit("screenshot-state-changed", false);
        false
    } else {
        let class_name = state.class_name.lock().unwrap().clone();
        let output_dir = state.output_dir.lock().unwrap().clone();
        if class_name.is_empty() || output_dir.is_empty() {
            let _ = app_handle.emit("screenshot-error", "Window class or output directory is empty");
            return false;
        }
        if !std::path::Path::new(&output_dir).exists() {
            let _ = app_handle.emit("screenshot-error", "Output directory does not exist");
            return false;
        }
        state.is_running.store(true, Ordering::Relaxed);
        let state_clone = state.clone();
        let app_handle_clone = app_handle.clone();
        std::thread::spawn(move || {
            while state_clone.is_running.load(Ordering::Relaxed) {
                let class_name = state_clone.class_name.lock().unwrap().clone();
                let output_dir = state_clone.output_dir.lock().unwrap().clone();
                let interval = *state_clone.interval_ms.lock().unwrap();
                let start = std::time::Instant::now();
                match capture_window(&class_name) {
                    Ok((rgb, w, h)) => {
                        match save_screenshot(&rgb, w, h, &output_dir) {
                            Ok(path) => {
                                let _ = app_handle_clone.emit("screenshot-saved", path);
                            }
                            Err(e) => {
                                let _ = app_handle_clone.emit("screenshot-error", format!("Save error: {}", e));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = app_handle_clone.emit("screenshot-error", format!("Capture error: {}", e));
                    }
                }
                let elapsed = start.elapsed().as_millis() as u64;
                if elapsed < interval {
                    std::thread::sleep(std::time::Duration::from_millis(interval - elapsed));
                }
            }
        });
        let _ = app_handle.emit("screenshot-state-changed", true);
        true
    }
}

fn spawn_hotkey_thread(state: Arc<AppState>, app_handle: AppHandle) {
    std::thread::spawn(move || {
        unsafe {
            let mut current_key = 0x78;
            let mut registered = RegisterHotKey(
                HWND(std::ptr::null_mut()),
                1,
                HOT_KEY_MODIFIERS(0),
                current_key
            ).is_ok();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0).as_bool() {
                if msg.message == WM_HOTKEY {
                    toggle_screenshot_session(&state, &app_handle);
                }
                let target_key = *state.hotkey_key.lock().unwrap();
                if target_key != current_key {
                    if registered {
                        let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), 1);
                    }
                    current_key = target_key;
                    registered = RegisterHotKey(
                        HWND(std::ptr::null_mut()),
                        1,
                        HOT_KEY_MODIFIERS(0),
                        current_key
                    ).is_ok();
                }
            }
        }
    });
}

#[tauri::command]
fn select_output_dir() -> Option<String> {
    let folder = rfd::FileDialog::new().pick_folder();
    folder.map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn start_screenshot(
    class_name: String,
    interval_ms: u64,
    output_dir: String,
    state: tauri::State<'_, Arc<AppState>>,
    app_handle: AppHandle
) -> Result<bool, String> {
    {
        let mut class_guard = state.class_name.lock().unwrap();
        *class_guard = class_name;
        let mut dir_guard = state.output_dir.lock().unwrap();
        *dir_guard = output_dir;
        let mut interval_guard = state.interval_ms.lock().unwrap();
        *interval_guard = interval_ms;
    }
    let is_running = state.is_running.load(Ordering::Relaxed);
    if !is_running {
        Ok(toggle_screenshot_session(&state, &app_handle))
    } else {
        Ok(true)
    }
}

#[tauri::command]
fn stop_screenshot(
    state: tauri::State<'_, Arc<AppState>>,
    app_handle: AppHandle
) -> Result<bool, String> {
    let is_running = state.is_running.load(Ordering::Relaxed);
    if is_running {
        Ok(toggle_screenshot_session(&state, &app_handle))
    } else {
        Ok(false)
    }
}

#[tauri::command]
fn set_hotkey(
    key_code: u32,
    state: tauri::State<'_, Arc<AppState>>
) -> Result<(), String> {
    let mut key_guard = state.hotkey_key.lock().unwrap();
    *key_guard = key_code;
    Ok(())
}

#[tauri::command]
fn update_config(
    class_name: String,
    interval_ms: u64,
    output_dir: String,
    state: tauri::State<'_, Arc<AppState>>
) -> Result<(), String> {
    let mut class_guard = state.class_name.lock().unwrap();
    *class_guard = class_name;
    let mut dir_guard = state.output_dir.lock().unwrap();
    *dir_guard = output_dir;
    let mut interval_guard = state.interval_ms.lock().unwrap();
    *interval_guard = interval_ms;
    Ok(())
}

#[tauri::command]
fn get_active_windows() -> Result<Vec<WindowInfo>, String> {
    Ok(get_windows())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = Arc::new(AppState {
        is_running: Arc::new(AtomicBool::new(false)),
        output_dir: Mutex::new(String::new()),
        class_name: Mutex::new(String::new()),
        interval_ms: Mutex::new(1000),
        hotkey_key: Arc::new(Mutex::new(0x78)),
    });
    let state_clone = state.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .setup(move |app| {
            let app_handle = app.handle().clone();
            spawn_hotkey_thread(state_clone, app_handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            select_output_dir,
            start_screenshot,
            stop_screenshot,
            set_hotkey,
            get_active_windows,
            update_config
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
