# LATCH

A fast, keyboard-first Windows command launcher built in Rust.

## Build

The project is designed to compile on GitHub Actions so a local MSVC installation is not required.

Every push to `main`, and every manually dispatched workflow run, builds the x64 Windows release executable.

## Download

Open the repository's **Actions** tab, select the latest **Build Windows EXE** run, and download the `latch-windows-x64` artifact.

## Local development

A Rust installation with Cargo is sufficient for editing, formatting, and checking the source. Building the MSVC Windows target locally requires the Windows MSVC build tools.
