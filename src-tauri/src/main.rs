#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::path::Path::new("/sys/module/nvidia").exists()
    {
        // Avoid flickering during video scaling on NVIDIA Wayland. NVDEC remains available.
        if std::env::var_os("WEBKIT_GST_DISABLE_GL_SINK").is_none() {
            std::env::set_var("WEBKIT_GST_DISABLE_GL_SINK", "1");
        }
        // GTK3 can render at twice the display resolution under fractional Wayland scaling.
        // Prefer XWayland on this driver, with Wayland as a fallback if X11 is unavailable.
        if std::env::var_os("DISPLAY").is_some()
            && std::env::var("GDK_BACKEND").as_deref() != Ok("wayland")
        {
            std::env::set_var("GDK_BACKEND", "x11,wayland");
        }
    }
    ffconverter_lib::run()
}
