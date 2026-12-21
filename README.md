# ButtonWeave

ButtonWeave 1.0 is a native macOS utility for customizing buttons and wheel actions on Logitech MX Master 3, MX Master 3S, and MX Master 4 mice. It is written in Rust with egui and communicates with the mouse locally over Bluetooth LE using HID++.

This is an independent, unofficial project. It does not include telemetry, accounts, or cloud sync.

## Features

- Read the connected mouse model, battery, charging state, firmware, and supported controls.
- Map supported mouse buttons and thumb-wheel directions to keystrokes, app launches, URLs, scroll actions, or no action.
- Configure single-click and double-click actions independently.
- Keep mappings active from the menu bar and optionally launch at login.
- Restore the mouse's original button behavior when mappings are removed or the app exits.

## Compatibility

- macOS 12 or later.
- Logitech MX Master 3, MX Master 3S, and MX Master 4 over Bluetooth LE.
- Other Logitech devices and USB receiver connections are not currently supported.

ButtonWeave needs macOS Input Monitoring to communicate with the mouse and Accessibility permission to send configured keyboard or mouse events. macOS may ask you to add the app manually under **System Settings → Privacy & Security**.

## Build from source

Requirements: macOS, Rust, and Xcode Command Line Tools (`clang`, `codesign`, and `sips`). The first build needs access to the configured Rust crate registry.

```bash
cargo test --bin buttonweave
scripts/build-app.sh
```

The app bundle is created at `dist/ButtonWeave.app` and ad-hoc signed for local use. It is not notarized, so macOS may require you to approve opening it. Rebuilding changes the app signature and can require refreshing its privacy permissions.

## Configuration and privacy

Mappings are stored locally in `~/Library/Application Support/LogiMouseRust/config.json`. The existing directory and macOS bundle identifier are retained to preserve settings and permissions for current installations. ButtonWeave does not upload configuration or collect input history.

The official Logi Options+ app may compete for access to the same device interface. If mappings stop responding, quit the other app and reconnect the mouse.

## Trademark notice

ButtonWeave is not affiliated with Logitech. Logitech, Logi Options+, and MX Master are trademarks of their respective owners. Product names are used only to identify compatibility.

## License

Released under the [MIT License](LICENSE).
