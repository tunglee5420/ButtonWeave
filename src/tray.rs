//! macOS 菜单栏状态项和菜单事件转发。

use eframe::egui::Context;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::sync::mpsc;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    ToggleLogin,
    Quit,
}

const SHOW_ID: &str = "logi-mouse.show";
const LOGIN_ID: &str = "logi-mouse.login";
const QUIT_ID: &str = "logi-mouse.quit";

pub fn set_background(hidden: bool) {
    let mtm = MainThreadMarker::new().expect("window changes run on the main thread");
    let policy = if hidden {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    };
    NSApplication::sharedApplication(mtm).setActivationPolicy(policy);
}

pub struct Tray {
    _icon: TrayIcon,
    login: CheckMenuItem,
    events: mpsc::Receiver<TrayEvent>,
}

impl Tray {
    /// 应在 eframe 创建回调（主线程）中调用。
    pub fn new(ctx: Context) -> Result<Self, String> {
        let (sender, events) = mpsc::channel();
        let show = MenuItem::with_id(SHOW_ID, "显示主窗口", true, None);
        let login = CheckMenuItem::with_id(LOGIN_ID, "登录时启动", true, false, None);
        let quit = MenuItem::with_id(QUIT_ID, "退出 ButtonWeave", true, None);
        let menu = Menu::with_items(&[&show, &login, &PredefinedMenuItem::separator(), &quit])
            .map_err(|e| format!("创建菜单失败：{e}"))?;
        let icon = load_icon().ok_or_else(|| "读取菜单栏图标失败".to_string())?;

        // Only menu actions are used. Avoid queuing every pointer move for the lifetime of the app.
        tray_icon::TrayIconEvent::set_event_handler(Some(|_| {}));
        let icon = TrayIconBuilder::new()
            .with_id("logi-mouse-tray")
            .with_menu(Box::new(menu))
            .with_tooltip("ButtonWeave")
            .with_icon_templated(icon)
            .with_autosave_name("com.litao.logimouse.statusitem")
            .with_menu_on_left_click(true)
            .build()
            .map_err(|e| format!("创建菜单栏图标失败：{e}"))?;

        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
            let event = match event.id.0.as_str() {
                SHOW_ID => Some(TrayEvent::Show),
                LOGIN_ID => Some(TrayEvent::ToggleLogin),
                QUIT_ID => Some(TrayEvent::Quit),
                _ => None,
            };
            if let Some(event) = event {
                let _ = sender.send(event);
                ctx.request_repaint();
            }
        })));

        Ok(Self {
            _icon: icon,
            login,
            events,
        })
    }

    pub fn poll(&self) -> Option<TrayEvent> {
        self.events.try_recv().ok()
    }

    pub fn login_checked(&self) -> bool {
        self.login.is_checked()
    }

    pub fn set_login(&self, enabled: bool) {
        self.login.set_checked(enabled);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        MenuEvent::set_event_handler(None);
    }
}

fn load_icon() -> Option<tray_icon::Icon> {
    const PNG: &[u8] = include_bytes!("../icons/tray-icon.png");
    let rgba = image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (width, height) = rgba.dimensions();
    tray_icon::Icon::from_rgba_with_scale(rgba.into_raw(), width, height, 2.0).ok()
}
