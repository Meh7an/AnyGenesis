AnyGenesis turns your own Sega Genesis / Mega Drive cartridge dump into a native game for your
computer. It contains no games and never downloads any; a game you build holds your ROM, so it
is for you only.

| System | Download |
|--------|----------|
| Windows 10 or 11 (x64) | `AnyGenesis-@VERSION@-windows-x64-setup.exe` |
| Windows 11 on ARM | `AnyGenesis-@VERSION@-windows-arm64-setup.exe` |
| macOS 11 or later on Apple Silicon | `AnyGenesis-@VERSION@-macos-arm64.dmg` |
| Linux x86_64 | `AnyGenesis-@VERSION@-x86_64.AppImage` |

- **Windows:** no administrator rights needed. The Windows programs are not code-signed yet: if
  you see "Windows protected your PC", choose "More info", then "Run anyway". With Smart App
  Control on, Windows blocks unsigned programs, the games you build too, and offers no
  exception for them.
- **macOS:** signed and notarized. Building games needs Apple's Command Line Tools:
  `xcode-select --install`.
- **Linux:** make the AppImage executable and run it. It needs glibc 2.28 or newer, a Vulkan
  driver, libxkbcommon-x11, and xdg-desktop-portal for file dialogs.

`SHA256SUMS` holds the checksum of every download.
