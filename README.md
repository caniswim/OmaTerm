# ![OmaTerm](docs/media/omaterm-cover.webp)

**A Wayland terminal for Omarchy with Vulkan-powered text animations.** Letters rise into place as you type and break into particles when you press Backspace. Switch your desktop theme and the open terminal picks up the new palette.

[**▶ Watch the 55-second demo**](docs/media/omaterm-demo.mp4) · [AI agents](#ai-agents) · [Install](#install) · [Use your foot profile](#use-your-foot-profile)

<a name="agentes-de-ia"></a>

## AI agents

The **Claude Code** and **Codex CLI** prompts support the same typing and deletion effects as the shell. The recording shows both clients running fullscreen. Watch the last word in each prompt as four presses of Backspace break up `diff` and the replacement letters rise into place.

[![Fullscreen Claude Code and Codex CLI prompts in OmaTerm. In both prompts, the letters in “diff” scatter as they are erased, then a new word appears.](docs/media/agentes-fullscreen.webp)](docs/media/agentes-fullscreen.mp4)

[Watch the recording at 60 fps](docs/media/agentes-fullscreen.mp4)

| Tested client | Launch in OmaTerm | Verified modes |
| --- | --- | --- |
| Claude Code 2.1.334 | `omaterm -e claude` | Classic and fullscreen (`/tui fullscreen`) |
| Codex CLI 0.173.0 | `omaterm -e codex` | Fullscreen and inline (`codex --no-alt-screen`) |

OmaTerm animates your edits in the prompt. Each client controls how it displays the agent’s response.

## One window, four themes

In this recording, `omarchy theme set` changes the entire desktop. Follow the terminal from the clouds of **Tokyo Night** to the light pastels of **Catppuccin Latte**. The background, text, and ANSI colors change together while the same shell session stays open.

[![A floating OmaTerm window on Hyprland follows the desktop through four theme changes. Select the preview to watch the full recording.](docs/media/desktop-preview.webp)](docs/media/omaterm-demo.mp4)

[**Watch in 1080p at 60 fps**](docs/media/omaterm-demo.mp4) · [Download the MP4](https://raw.githubusercontent.com/caniswim/OmaTerm/main/docs/media/omaterm-demo.mp4)

<details>
<summary><strong>View all four themes</strong></summary>

| Tokyo Night | Gruvbox |
|:---:|:---:|
| [![OmaTerm over violet and orange clouds in Tokyo Night](docs/media/desktop-tokyo-night.webp)](docs/media/desktop-tokyo-night.webp) | [![OmaTerm in Gruvbox over a forest painting](docs/media/desktop-gruvbox.webp)](docs/media/desktop-gruvbox.webp) |
| **Catppuccin Latte** | **Everforest** |
| [![A light terminal window against the pastel Catppuccin Latte wallpaper](docs/media/desktop-catppuccin-latte.webp)](docs/media/desktop-catppuccin-latte.webp) | [![A dark terminal window over misty mountains in Everforest](docs/media/desktop-everforest.webp)](docs/media/desktop-everforest.webp) |

</details>

## Typing, deletion, and scrolling

Watch `motion.yaml` become `motion.toml` at the prompt. **Rise** moves each new letter into place, **Shatter** breaks up the letter you erase, and **Ease** glides the cursor to its next position. Scrolling is animated too.

![In a Gruvbox terminal, the user types a bat command, corrects the extension with Backspace, and displays the TOML file.](docs/media/motion.gif)

To adjust the effects, edit `~/.config/omaterm/settings.toml` and open a new window. The defaults are shown below.

```toml
[motion]
keypress      = "rise"
delete_mode   = "shatter"
cursor_motion = "ease"
feed_lift     = "smooth"
duration      = 240
intensity     = 1.0
```

## Install

OmaTerm needs a Wayland session, an active Omarchy theme, and a Vulkan driver. To build it, you’ll need Rust and Cargo, a C compiler, pkg-config, SDL3, wayland-scanner, wayland-protocols 1.46 or later, Pango, Cairo, FreeType, Fontconfig, fcft 3.3 or later, and Pixman.

```sh
git clone https://github.com/caniswim/OmaTerm.git
cd OmaTerm
cargo build --release --locked
install -Dm755 target/release/omaterm ~/.local/bin/omaterm
install -Dm644 packaging/omaterm.desktop ~/.local/share/applications/omaterm.desktop
```

Open **OmaTerm** from the app launcher, run `omaterm` from a shell, or launch straight into an editor with `omaterm -e nvim`. To make **Super+Enter** open OmaTerm in Omarchy, put `omaterm.desktop` on the first line of `~/.config/xdg-terminals.list`. Check the selection with `xdg-terminal-exec --print-id`.

### Drag and drop

Drop files or folders from your file manager onto an OmaTerm window to insert their paths at the prompt. Drop several at once to paste them in order. OmaTerm quotes local paths on the main screen and leaves off the surrounding quotes in full-screen terminal apps. You can also drop selected text or a link. Programs that enable bracketed paste receive the whole drop as one paste.

## Use your foot profile

If you already have the font, size, and padding you like in foot, point OmaTerm at the same configuration file. The screenshot shows Neovim with the terminal background at **85% opacity**. The wallpaper shows through the background while the text stays crisp.

![Neovim editing motion settings in a translucent OmaTerm window over a mountain sunset illustration](docs/media/omaterm-glass.webp)

```sh
mkdir -p ~/.config/omaterm
ln -s ../foot/foot.ini ~/.config/omaterm/foot.ini
```

OmaTerm reads the font settings, palette, cursor, scrollback size, scroll wheel multiplier, and `TERM` from the profile. Color and opacity changes take effect in open windows. Set `blur=yes` to request background blur from the compositor. Open a new window to apply a font change.

| Action | Shortcut |
| --- | --- |
| Increase font size | **Ctrl + Plus** or **Ctrl + Equals** |
| Decrease font size | **Ctrl + Minus** |
| Reset to the configured size | **Ctrl+0** |
| Select and copy | Drag to select, then press **Ctrl+Shift+C** |
| Paste | **Ctrl+Shift+V** |

Zoom applies to the current window. The equivalent numeric keypad keys also work.

## Performance

On a Radeon RX 6800 XT running Hyprland at 4K and 60 Hz, 95th-percentile typing latency fell from **83.04 ms to 33.43 ms** after optimization. Timing starts when input reaches the PTY and ends when the compositor presents a frame showing the result. In the final run, the longest interval between frames was **16.67 ms** across the three workloads. Tests above 120 fps used a virtual display. [Method and results by operation](verification/latencia.md)

To measure latency on your own display, run `omaterm --measure`. It opens a window for about eight seconds and reports typing, deletion, and scrolling latency.

<details>
<summary><strong>Reproduce the tests</strong></summary>

- `cargo test --locked --workspace` exercises the VT core, PTY, keyboard handling, and animation states.
- `python3 verification/virtual-display.py --interactive` tests input, zoom, and live theme changes in an isolated compositor.
- `python3 verification/foot-text.py` and `python3 verification/foot-surface.py target/release/omaterm` compare the grid, text rendering, and transparency against foot.
- `verification/check-keypress.sh` checks 5,800 keypress samples against the original animation formulas. The deletion suite compares 96 Vulkan frames. [Reference frames and Metal comparison](verification/deletion/README.md)

</details>

## Credits

OmaTerm is an independent Linux port of **Metalterm** by **Alex Shumihin (pioner92)**. The terminal core, motion algorithms, and reference shaders come from Metalterm. OmaTerm brings that work to Wayland and Vulkan and integrates it with Omarchy themes. [Original Metalterm project](https://github.com/pioner92/metalterm) · [Upstream revision used for the port](https://github.com/pioner92/metalterm/tree/6a4306a33ab287d359da516ded21c34d30b21791) · [MIT license](LICENSE) · [Third-party credits](THIRD_PARTY_NOTICES.md)
