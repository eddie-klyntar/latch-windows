# LATCH

LATCH is a keyboard-first Windows application launcher built in Rust with native Win32 APIs.

**Application version:** 0.0.0.1

## Included in 0.0.0.1

- Native Windows application window and controls.
- System-wide Ctrl+Alt+Space shortcut to show or hide the launcher.
- Application discovery from the current user's and all users' Start Menu folders.
- Discovery of supported shortcuts and executables on the user and public desktops.
- Live, multi-term application-name filtering.
- Keyboard navigation: Enter to launch, Down Arrow to browse, Escape to hide.
- Launching through the Windows Shell so .lnk and .url shortcuts are resolved by Windows.
- Refresh button to rescan application locations.
- Close-to-hide behavior; use Ctrl+Alt+Space to reopen or the Quit button / Ctrl+Q to exit.

## Application discovery scope

This first release indexes .lnk, .exe, and .url entries found in these locations:

- %APPDATA%\Microsoft\Windows\Start Menu\Programs
- %PROGRAMDATA%\Microsoft\Windows\Start Menu\Programs
- %USERPROFILE%\Desktop
- %PUBLIC%\Desktop

The scan is recursive with a depth and result cap to keep startup predictable. This is not yet a complete inventory of every installed MSIX/UWP application.

## Build

The project is designed to compile on GitHub Actions. A local MSVC toolchain or Windows SDK is not required on the development laptop.

Every push to main builds a release executable for x64 Windows using the x86_64-pc-windows-msvc target. GitHub's Windows runner supplies the native build environment.

## Download

Open the repository's **Actions** tab, select the latest **Build Windows EXE** run, and download the **latch-windows-x64** artifact. Artifacts are retained for three days.

## Versioning note

The user-facing application version is 0.0.0.1. Cargo package versions follow Semantic Versioning's three-component format, so Cargo.toml uses 0.0.1 while LATCH displays and documents 0.0.0.1.
