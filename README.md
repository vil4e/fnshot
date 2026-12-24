# Fnshot

[Русский](README.ru.md)

One-key screenshots for Windows. Rust, Win32 and Direct2D, a single exe with no installer.

![Press the key, select an area, add an arrow, blur and text, copy](demo.gif)

## Running

You need Windows 10 or 11. A ready-made exe is in Releases. It is not signed, so Windows may warn you
the first time you start it.

`fnshot.exe` lives in the tray. On first start it asks you to press the key you want to use (PrtScn by default).
Starting the exe again takes a screenshot right away, so you can bind it to a mouse or keyboard button
in the vendor's software.

Some keyboards never report Fn to Windows. No program can catch it there, so pick another key.

## Capturing

![Selected area with annotations and the toolbar](preview.png)

| Action | What it does |
|---|---|
| Drag | select an area |
| Click | take the window under the cursor |
| `Ctrl+A` | the whole monitor |
| `C` before selecting | copy the pixel color |
| Arrows, `Shift`+arrows | move the area, resize it |
| `1`–`7` | pencil, marker, arrow, box, blur, text, step number |
| Mouse wheel | thickness |
| `Ctrl+Z`, `Ctrl+Y` | undo, redo |
| `Enter`, `Ctrl+C`, double click | copy |
| `Ctrl+S` | save to `Pictures\Fnshot` |
| `Esc`, right click | exit, one step back |

The key does not work while a window running as administrator is active.

Settings are in `fnshot.ini` next to the program. The interface is Russian on Russian Windows and English
everywhere else; set `lang = ru` or `lang = en` there to choose it yourself.

## Building

```powershell
cargo build --release
```

If the folder path is long and `link.exe` fails with LNK1104, build into a short folder:

```powershell
$env:CARGO_TARGET_DIR = "C:\t"; cargo build --release
```

## License

[MIT](LICENSE)
