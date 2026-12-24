# GodRemote

**English** · [Español](README.md)

A remote connection manager written in Rust, in the style of MobaXterm: a
hierarchical tree of hosts that you rearrange by dragging (with colors,
tags, favorites, saved views and folders that fill themselves from Ansible,
the cloud or Proxmox), tabbed terminals (SSH, Telnet, serial port) with
built-in tmux, which take the server's clipboard, links and images (OSC 52,
OSC 8, sixel, kitty and iTerm2) and jump between commands (OSC 133), an SFTP
and FTP/FTPS browser (also with a server in each pane) and a remote file
editor, built-in remote desktops (RDP and VNC), its own X server for remote
graphical applications, tunnels with their own manager, a key manager, SSH
authentication with certificates, a second factor (TOTP) and security keys,
customizable keyboard shortcuts, snippets with shortcuts, split view and
simultaneous typing in several terminals, named workspaces, triggers,
session recording and command history, step-by-step connection
diagnostics, a server info bar with the detail of each value, a status
dashboard for the hosts in a folder with scheduled checks, settings
inherited per folder, import from other tools, encrypted sync of the
configuration between your computers, folders of hosts shared with
teammates, customizable themes, an interface in Spanish and English, an
encrypted vault for credentials (with named credentials shared by several
hosts, and which can also read them from KeePass or Bitwarden), and
`ssh://` links and a command line to open it from outside.

**Downloads:** the
[latest published release](https://github.com/marc-mora/GodRemote/releases/latest)
has, for each of the two editions, an installer and a portable `.zip` for
Windows, a universal application (`.dmg`, Intel and Apple Silicon) for macOS
and a `.deb` package and a `.tar.gz` for Linux (Ubuntu 22.04, Debian 12,
Fedora 36 or newer: it needs glibc 2.35), with their checksums in
`SHA256SUMS.txt`. The executables do not carry a developer certificate's
signature: Windows and macOS warn you the first time (see
[how to open them](#unsigned-executables)). Since 0.16, the full edition
[updates itself](#updating-itself). GodRemote is free software, under the
[GPL version 3 or later](#license).

![SSH terminal](docs/terminal.png)

*The screenshots show the interface in Spanish.*

![Server info bar and terminal background](docs/barra-y-fondo.png)
![Split view with broadcast](docs/vista-dividida.png)
![Typing in several terminals at once](docs/difusion.png)
![Tabs with custom names and an activity notice, highlighted words and IP and MAC addresses, and a localhost link that opens through its server](docs/pestanas-y-enlaces.png)
![Tunnel manager](docs/tuneles.png)
![Command palette](docs/paleta.png)
![Confirmation when pasting several lines, and folder color](docs/protecciones.png)
![One command on several hosts](docs/varios-equipos.png)
![Status dashboard for a folder, with alerts](docs/panel-estado.png)
![Vault viewer](docs/baul.png)
![Syncing folders over SFTP](docs/sftp-sincronizar.png)
![Built-in X server](docs/servidor-x.png)
![Snippets with keyboard shortcuts](docs/snippets.png)
![Built-in remote desktop](docs/escritorio.png)
![Themes](docs/temas.png)
![Theme following the system](docs/tema-automatico.png)
![Settings](docs/ajustes.png)

## What it does

| Area | Feature |
|------|---------|
| **Hosts** | Tree of folders and subfolders, search (also by `#tag` and in the notes), move (also by dragging), duplicate, rename and delete. Colors on folders and hosts, and marks for the protocol and for the hosts that connect via a jump host. Tags, favorites, recent connections and saved views: virtual folders that fill themselves with the hosts that match a search. Quick connect `user@host[:port]`, which also accepts a whole pasted `ssh` command, and temporary connections that connect without saving the host. Wake-on-LAN to power on a host that is off. Creating many hosts at once by pasting a list or a CSV, with a preview before anything is created, and copying a host as an `ssh` command (with no passwords) to hand to someone else. Each host's notes can be read by hovering over it and from its tab. |
| **Folders with values** | A folder can give its hosts the user, the authentication, the jump hosts, the tags, tmux, the keepalive, the permission for old SSH algorithms, the color, the terminal background and the info bar. |
| **Inventory folders** | Folders whose hosts come from an Ansible inventory, from AWS, Azure or Google Cloud (through their official tool) or from a Proxmox node, and update themselves. Nothing from the inventory is run. |
| **Import and backup** | Imports hosts from `~/.ssh/config`, PuTTY and MobaXterm. Backup of the whole configuration in a single file. |
| **Sync** | The configuration (hosts, views, snippets, tunnels, workspaces, themes, settings and the vault) is kept the same on all your computers through a folder you already replicate (Dropbox, Syncthing, a network drive…), in a single encrypted file. Item-by-item merge; clashing changes are asked about. |
| **Shared folders** | Publish a folder of hosts in an encrypted file for your teammates (without passwords or commands) or subscribe to someone else's: it appears in the tree, read-only, and updates itself. |
| **SSH** | Built-in terminal (xterm-256color, 10,000-line scrollback, selecting words and lines with a double and triple click, scrolling the scrollback when dragging outside, copy/paste also with `Ctrl+Shift+C/V` or the right button, mouse for `htop`, `mc`, `vim`…). Configurable keepalive, per host or per folder. |
| **Old switches and routers** | A checkbox per host or per folder, off by default, allows the SSH algorithms that are no longer secure but are the only ones they speak. They are added after the usual ones, and the tab that uses them says so. Full edition only. |
| **SSH authentication** | Password, keyboard-interactive (PAM, OTP codes), private key (OpenSSH, PEM, PuTTY `.ppk`), OpenSSH certificates, SSH agent (the OpenSSH one, Pageant on Windows, or a password manager's such as Bitwarden or 1Password) and FIDO2 security keys through the agent. The second-factor code (TOTP) can be filled in automatically when connecting. |
| **Jump hosts (bastions)** | Each host has its own ordered list of SSH jump hosts, like `ProxyJump a,b,c`. Works for SSH, SFTP, Telnet, VNC and built-in RDP. |
| **Tunnels** | Local (`-L`), remote (`-R`) and dynamic SOCKS5 (`-D`) forwarding. Tied to a session (they open with its terminal and close with the last of its consoles) or saved in the **tunnel manager**, which starts and stops them without opening a terminal. |
| **Browser** | **🌐 Browser** opens the browser you already have installed (Chromium, Chrome, Edge, Brave) with all its traffic going out through the SSH connection of the chosen host, with a profile of its own for that host. In that window `localhost` is the server's: you type whatever address and port you want (`localhost:8006` for a Proxmox) with nothing to configure. The `localhost` addresses the server prints in the terminal open there with one click. |
| **X11** | Its own X server, written in Rust and built in: remote graphical applications (classic, GTK 3, GTK 4, Qt 5, Tk, Motif, Java) are shown in a tab without installing VcXsrv, Xming or XQuartz, with their windows (move, resize, minimize, maximize) and the pointer each application asks for; experimentally, each one in its own system window. The system X server can also be used. Forwarding over SSH with an authentication cookie. |
| **Agent and proxy** | Forwarding the SSH agent to a host (like `ssh -A`) and going out through a corporate HTTP or SOCKS5 proxy. |
| **Host verification** | Uses `~/.ssh/known_hosts`, shared with OpenSSH. Asks the first time. If the server's key changes, it stops the connection and shows you the saved and the received fingerprints so that you can decide (see "When a server's key changes"). |
| **Terminal** | Search on screen and in the scrollback, logging the session to a file, automatic reconnection if the network drops (also with the window minimized) and reopening the tabs on startup. Links that open with one click (also those with their own text, OSC 8; if the text looks like another address, you are asked first) and text highlighted by your own rules: words (errors in red, warnings in yellow…), IP and MAC addresses and regular expressions, each in any color you like. Programs on the server can copy to the clipboard (OSC 52), never read it. If the shell marks its commands (OSC 133), you can jump from one to another, copy their output, and a mark in the margin says how each one finished. Images inside the terminal with sixel, kitty and iTerm2 (chafa, img2sixel, timg…), also inside tmux. **🗗 Another console** on the same host and in the same folder without logging in again, **⬆ Become root** over the session that is already open, files uploaded by dropping them onto the terminal's tab, and `Ctrl+Shift+Z` to reopen the last closed tab. |
| **Containers** | Docker, Podman and Kubernetes on a host (over SSH) or on this computer: list them, open a shell in a tab, follow the log, and start, stop or restart. |
| **tmux** | If the server has tmux, the session is chosen or created when connecting, and after a drop you go back to it with whatever it had running. |
| **Triggers, recording and history** | Rules that notify you (or, if explicitly asked to, answer) when some text appears in a terminal's output, and a notice when a long command finishes in a tab you are not looking at. Session recording with its timing (asciicast, `.cast`) and a built-in player. History of the commands run on each host, with search. |
| **Tabs** | They are reordered by dragging, renamed with a double-click, carry the color of their folder (production in red) and let you know when there is new output (or the bell rings) in one you are not looking at. If they do not fit, they scroll with the wheel or with arrows, and a list shows them all. A title bar integrated into GodRemote's own (by default on Windows). |
| **Command palette and shortcuts** | `Ctrl+Shift+P` and type: jump to a host, a tab, a snippet, a tunnel or an action. Shortcuts to switch, open and close tabs, open another console, search, copy and paste, which can be changed in the settings. |
| **Opening from outside** | `ssh://`, `sftp://`, `rdp://`, `vnc://` and `telnet://` links (with confirmation) and a command line (`godremote ssh ana@server`), in the window that is already open. |
| **Safeguards** | Asks before pasting several lines and before closing tabs (or the application) with connected sessions or with edited files not uploaded. |
| **Connection diagnostics** | When a host does not connect, it goes through the connection step by step (DNS, TCP, proxy, jump hosts, greeting, algorithms, server key and, if asked, authentication) and says where it fails and what to try. The report carries no secrets and can hide names and addresses. |
| **Automation** | Commands that are sent automatically when connecting to a host, and running a command on all the hosts in a folder, collecting the output and the exit code of each one, with identical outputs grouped and the differences shown. |
| **Connect to all** | Every host in a folder, a saved view, an inventory or a shared folder, in one go: a list with checkboxes, four at a time, as tiles and typing in all of them at once if you like. It can be stopped, and at the end a single notice says which ones did not get in. |
| **Split view** | Several terminals at once, tiled; can be combined with broadcast. |
| **Activity panel** | A single list with everything running in the background — transfers, tunnels, followed and watched files, scheduled copies, the status dashboard, browsers, a command across several hosts, "Connect to all" and the download of a new version — what failed, and a way to stop it and go where it is, with a counter in the status bar. |
| **Presentation mode** | A switch that hides host names, user names, folder names and addresses everywhere in the interface, showing them as "host-1", and does not show tags or notes, for sharing your screen or recording a video. Connecting still uses the real data. |
| **Workspaces** | Named sets of tabs, with their split view and, if you like, the tunnel manager's tunnels and the status dashboard, that open all at once from the menu, the palette or the command line. |
| **SFTP** | Two panes (local / remote), recursive upload and download with progress and cancellation, create folder, rename and delete. Selecting several by dragging the mouse or with Shift+click, elevation with sudo, the detail of every error, drag and drop from the system, permissions (`chmod`), resuming half-finished transfers and syncing folders with a plan shown beforehand. Another server in the left pane to copy from one to the other (with buttons, with the menu or by dragging), sorting and filtering the lists, comparing folders (also by contents) and bookmarks. Dropping something on top of a folder in the other pane leaves it inside that folder. Following a file on the server (like `tail -F`, but without losing your place on reconnect), comparing two files line by line and copying from one to the other, and scheduled folder copies every so many minutes. It can be opened over a terminal's SSH connection, follow its folder, open a terminal in the one shown, copy paths and edit remote files with the local editor or in a tab of its own. With sudo mode on, whatever is edited there, followed or compared is also opened as root, with a visible mark. If the connection drops, it goes back to the same folder by itself and uploads what was saved meanwhile. Dates in local time. |
| **FTP and FTPS** | Full edition only. The same two-pane browser as SFTP, with explicit or implicit FTPS (or unencrypted, with a warning), a checked certificate, resuming, permissions, syncing and comparing folders, and copying between servers, also through SSH jump hosts and the outbound proxy. |
| **Remote editor** | Edits a file on the server (up to 4 MB) in a tab: simple highlighting, find and replace, go to line. It saves without breaking the owner, permissions or line endings, and warns you if the file changed on the server. From a browser with sudo, root's files too. |
| **RDP** | Built-in client in a tab, with the desktop resized to the tab without reconnecting, this computer's keyboard layout, files through the clipboard, sound and a **Type** button for where you can't paste; or the system's external client (FreeRDP / `mstsc`). |
| **VNC** | Built-in client (RFB 3.3–3.8; Raw, CopyRect, Hextile, ZRLE; VNC password), with a **Type** button for where you can't paste. |
| **Telnet and serial** | Terminals for Telnet and for serial ports (`COM3`, `/dev/ttyUSB0`…). |
| **Snippets** | Named texts and commands that are sent to the terminal from the menu or with their own keyboard shortcut (`Ctrl+Alt+D`, `F6`…). They are written by hand or recorded by typing, and accept variables (`{{host}}`, `{{?Question}}`). |
| **Broadcast** | What you type in one terminal is sent at the same time to all the open terminals or only to the ones you choose. |
| **Info bar** | Under each SSH terminal: server name, system, uptime, CPU, memory, disk, network… You choose what is shown, in what order and how often it is updated, for all hosts or for each host or folder, and whatever goes over the threshold is summarized at the end, on the right, with the two worst and a "+N" ("⚠ /home:95% /:80% +2"). Clicking a value opens its detail: all the disks, the processes that use the most, CPU, memory and network graphs, logged-in users and the system sheet. |
| **Status dashboard** | All the SSH hosts in a folder at once: connection, latency, CPU, load, memory, fullest disk, uptime and a trend sparkline; threshold alerts with history. Scheduled checks of your own (a command and when it passes), also with the window closed. |
| **Themes** | Light or dark according to the operating system, changing along with it. Five built-in themes (the light one with measured contrast) and a live editor for colors, fonts and font sizes, line spacing, spacing and borders. Import and export as JSON. |
| **Terminal background** | A text, an ASCII drawing or an image behind the text, with whatever opacity you want. Per theme or per host. |
| **Keys** | Lists the keys in `~/.ssh` and its own, with their certificates, and what is loaded in the agent; generates Ed25519 / ECDSA pairs (with an optional passphrase), imports keys and copies the public key. |
| **Credentials** | Encrypted vault with a master password (Argon2id + XChaCha20-Poly1305). Passwords are only saved after a successful authentication. Named credentials used at the same time by several hosts and folders, which can be created from the password already saved for another host. It locks itself after a while without activity (or only when GodRemote closes) and has a viewer to review and delete what is stored. It can be unlocked with Windows Hello (fingerprint, face or PIN), with the desktop keyring on Linux or, experimentally, with Touch ID. A credential can hold the text of a pasted **private key**, instead of a file on disk, and several hosts can use it. |
| **KeePass** | A host's password, user and TOTP can come from an entry in a KeePass database (`.kdbx`). GodRemote only reads it. |
| **Bitwarden** | The same from a Bitwarden entry (or from your own server, such as Vaultwarden), with its official `bw` tool. The master password is asked for when connecting and is not saved. |
| **Network profiles** | Named profiles (office, home, VPN) that keep as one block the outbound proxy, the default jump hosts and the SSH agent, and are switched in one click from the status bar. A host's own form always wins over the profile. Optionally they pick themselves by looking at the machine's configuration (DNS suffixes, wireless network), without scanning the network. |
| **Watched files** | Looks at a file on a server every so often and tells you if it changes (date, size and SHA-256 sum), with the comparison against the last known copy. Over SFTP only, without running anything on the server. |
| **Desktop notifications** | The desktop shows a notification when a long command finishes, a trigger fires, a check fails, a transfer ends or a connection is lost, even if GodRemote is minimized. Clicking it opens the tab that caused it. You choose what to be notified about, or switch them off. |
| **Crash reports** | If GodRemote closes by itself it leaves a report on your computer (date, version, system and backtrace), which is not sent anywhere, and says so when you open it again. |
| **Language** | Spanish or English: the operating system's, or the one you choose in the settings. |
| **Local terminal** | With the shell you choose: PowerShell, cmd, WSL or Git Bash on Windows; bash, zsh, fish… on Linux and macOS. |
| **New version** | In the full edition, GodRemote keeps itself up to date: at most once a day it checks whether there is a new version, downloads it, checks its signature and installs it when you close GodRemote. It never closes or restarts on its own, and you can keep just the notice or turn it all off. **⚙ Settings → About** shows the version, the edition and the license. |
| **What's new** | The first time you open each version, a tab tells you what it brings: in groups, with one or two sentences per improvement and where it is. See it again from **⚙ Settings → About** or with "What's new" in the palette. |

## Building and running

You need Rust 1.95 or later, a C compiler, CMake and NASM (the cryptographic
libraries use them).

```bash
cargo run --release
```

On Linux you also need the usual desktop libraries. On Debian/Ubuntu:

```bash
sudo apt install build-essential cmake libxkbcommon-x11-0 libgl1 libegl1
```

The full edition also needs ALSA for the sound of the built-in RDP
(`sudo apt install pkg-config libasound2-dev`).

### Automated builds and tests

Every change that is pushed goes through GitHub Actions
(`.github/workflows/ci.yml`):

- **Linux**: formatting, all the tests of both editions (including the ones
  that need real servers: `sshd`, `telnetd`, `x11vnc`, FreeRDP, vsftpd, a
  Vaultwarden with `bw`, chafa and img2sixel, X clients) and `clippy` with
  no warnings.
- **Windows and macOS**: native build and the tests that do not depend on
  Unix servers.
- **On Windows**, in addition, the built-in RDP client against the Remote
  Desktop of the CI's own Windows Server (`tests/rdp_windows.rs`): NLA,
  certificate, desktop, mouse and keyboard, live resizing, wrong password,
  a session with sound and a clean close (and, as extras, uploading files,
  the Spanish keyboard and **Type** with accents, ñ and €). If the server
  cannot be set up, the test is skipped with a warning; if it was ready and
  the client fails, the run turns red, with screenshots of each phase as an
  artifact.
- **On all three**, the real application: it opens, paints its window, saves
  a screenshot (kept as an artifact of the run) and closes. This is what
  `GODREMOTE_CAPTURA=fichero.png godremote` does, and the exit code says
  whether the window actually got painted.
- **The update key**: a job of its own ("Clave de las actualizaciones")
  signs a test file with the private key and checks that the repository's
  public key accepts it, so that a wrong key is noticed that day and not on
  the day a version is published (see [The update key](#the-update-key)).

### Publishing a version

You create the `vX.Y.Z` tag, the same version `Cargo.toml` says: with `git`
or from the web (*Releases → Draft a new release*, typing the new tag and
publishing). Besides running the tests, the CI:

1. builds, without waiting for them to finish, the native executables of
   both editions for Windows, Linux and macOS, and checks that they start;
2. makes the packages with `empaquetado/empaquetar.sh` (it works just the
   same by hand): `.tar.gz` and `.deb` on Linux (built on an old Ubuntu so
   that it works on more distributions), `.tar.gz` and `.dmg` with the
   universal application on macOS, and `.zip` and a per-user installer (Inno
   Setup, no administrator rights) on Windows;
3. tests them with `empaquetado/probar.sh`: it installs the `.deb` and opens
   it; it mounts the `.dmg`, copies the application, checks its signature
   and opens it; and on Windows it installs silently, opens what was
   installed, checks that with a window open the installer waits without
   touching anything, and updates on top;
4. if the packages and the tests on all three systems came out fine, adds
   the packages to the newly created release, with their checksums in
   `SHA256SUMS.txt` (or creates the **Release**, if the tag was pushed with
   `git`); if anything failed, it publishes none of them. If it is left
   halfway, **Re-run failed jobs** uploads only what is missing: a package
   that is already published is not replaced and, if it is different, the step
   fails and says which one. If `docs/versiones/vX.Y.Z.md` exists, it serves
   as the release notes;
5. and, last of all, uploads `actualizacion.json` and its signature,
   `actualizacion.json.sig`: what installed copies look for in order to
   [update themselves](#updating-itself).

Each version also carries its news inside the program, in Spanish and in
English: `docs/novedades/X.Y.Z.es.md` and `docs/novedades/X.Y.Z.en.md`,
registered in `RELEASES` (`src/whats_new.rs`). Without those of the version
in `Cargo.toml` the tests fail. How to write them is explained at the top of
`src/whats_new/notes.rs`.

The packages can also be requested without publishing a version: by hand
from the *Actions* tab, or by putting `[ejecutables]` in a commit message.
They are downloaded as artifacts of the run. This is also a rehearsal of the
signature: it is made and checked, but nothing is published.

#### The update key

GodRemote only installs on its own what is signed with one of the keys in
`empaquetado/claves-actualizacion.pub`, which is built into it. The key pair
is made only once:

1. Create it:

   ```bash
   ssh-keygen -t ed25519 -N "" -C "GodRemote" -f godremote-actualizaciones
   ```

   The PowerShell that comes with Windows does not take the empty quotes:
   leave out `-N ""` and press Enter both times it asks for a passphrase.
   (It must not have one: the CI could not type it.)
2. The private half, `godremote-actualizaciones`, is pasted whole, with the
   `BEGIN` and `END` lines, into a repository secret called
   `CLAVE_ACTUALIZACIONES` (*Settings → Secrets and variables → Actions →
   New repository secret*). Only two CI jobs receive it: "Clave de las
   actualizaciones", which checks on every push that it pairs with the
   public one, and "Firmar la actualización", when publishing.
3. The public half, the line in `godremote-actualizaciones.pub`, is added at
   the end of `empaquetado/claves-actualizacion.pub` **before** creating the
   version: installed copies check with the keys they were built with.
4. The private half is also kept somewhere safe (a password manager) and
   deleted from the disk: GitHub does not show it again.

What happens if…

- **The secret is missing, or there is no public key**: the version is
  published all the same, with a warning in the run's summary. Installed
  copies tell you about it, but it has to be installed by hand.
- **The key is not the right one** (another one, incomplete, with a
  passphrase): "Clave de las actualizaciones" turns red on the next push,
  with the reason. If a version is published like that, the packages come
  out and "Firmar la actualización" turns red: fix the secret and repeat
  just that job with **Re-run failed jobs**.
- **You want to change the key**: add the new public key below the current
  one and publish a version still signed with the old one. For the next
  version, change the secret to the new key; the old public key can then be
  removed. Anyone who skips the version in between has to install one by
  hand.
- **The private key is lost**: create another one and change the secret and
  the public key. Installed copies do not accept the new signature: they
  tell you about the version, and that time it has to be installed by hand.
  To avoid getting there, you can add from the start the public half of a
  second key kept elsewhere.
- **Someone else gets hold of it**: change it as soon as possible, as above,
  with two versions in a row; the second one no longer has the old public
  key.

### What the window is rendered with

On Linux and macOS, OpenGL. On **Windows, DirectX 12**: it also works where
there is no OpenGL driver (virtual machines, servers without a graphics
card, some remote desktop sessions), because DirectX comes with a software
mode. If DirectX does not start, OpenGL is tried, and if neither works a
dialog box says why. The `GODREMOTE_RENDER` environment variable (`directx`
or `opengl`) picks one by hand.

### Windows executable from Linux

With `mingw-w64` and `nasm` installed:

```bash
rustup target add x86_64-pc-windows-gnu
```

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

The result is a single `godremote.exe` that depends only on system DLLs.

### Two editions: full and "hardened SSH"

The built-in RDP client depends on IronRDP, whose dependencies pin a
pre-release version of `rsa` that prevents Cargo from choosing the latest
version of the SSH library (russh). That is decided at build time, so there
are two editions of the same code:

| Edition | Built-in RDP | FTP and FTPS | Old SSH algorithms | SSH library | How it is built |
|---------|--------------|--------------|--------------------|-------------|-----------------|
| **Full** (`godremote`) | Yes | Yes | With permission, host by host | russh 0.65.1 | `cargo build --release` |
| **Hardened SSH** (`godremote-reforzado`) | No (RDP with the external client) | No | No | russh 0.65.4 | `cargo build --release --manifest-path reforzado/Cargo.toml --target-dir target` |

The hardened edition does not include TLS, and so it has no FTP either: it
reads FTP hosts and lets you edit them (they are kept as they are), but it
does not connect to them. For the same reason it does not update itself: it
neither asks about new versions nor downloads them. It does not include the
old SSH algorithms either: it keeps each host's permission, but does not use
it, and says so when the connection fails (see "Old switches and routers").

Both can be downloaded prebuilt, for Windows, Linux and macOS, from the
[releases page](https://github.com/marc-mora/GodRemote/releases)
(`GodRemote-…` is the full one and `GodRemote-ssh-reforzado-…` the hardened
SSH one). They use the same configuration folder, so you can switch from one
to the other.

Version 0.65.1 lacks several hardening measures against malicious SSH
servers, released between 0.65.2 and 0.65.4. If you use neither the built-in
RDP nor FTP and have no hosts that only speak old SSH algorithms, or you
connect to servers you do not fully trust, use the hardened edition.
**⚙ Settings → About** says which edition and which version of the library
you are using, and so does **Remote desktop and X11**; in the full edition
it also lets you turn off the built-in RDP so that RDP always opens with the
external client (that changes the client, not the library).

`reforzado/` has its own `Cargo.toml` and `Cargo.lock` because a
`Cargo.lock` also includes the optional dependencies; a test checks that the
two dependency lists do not drift apart. When IronRDP stops pinning that
version, `cargo update -p russh` will be enough and the second edition will
no longer be needed.

## Usage

- **➕ Session** creates a host; **📁 Folder** creates a folder inside the
  selected one (its arrow also offers the inventory folder).
- **Double-clicking** a host connects. **Right-clicking** offers edit,
  duplicate, move, delete, the color and the alternative ways of opening it.
  Hosts and folders can also be moved by dragging them (see "Tree: drag,
  colors and marks").
- In the terminal:
  - `Ctrl+C` copies if there is selected text and otherwise sends the
    interrupt. `Ctrl+Shift+C` (or `Ctrl+Insert`) copies the selection and,
    if nothing is selected, sends nothing.
  - `Ctrl+V`, `Ctrl+Shift+V` and `Shift+Insert` paste, with the multi-line
    paste warning.
  - On macOS, `Cmd+C` and `Cmd+V` instead of `Ctrl+C` and `Ctrl+V`.
  - After using a button or a menu on the bars (**A+**, **🎬 Record**,
    **📡 Broadcast**…), the keyboard goes back to the terminal by itself,
    unless something to type in was opened. While a menu is open nothing
    reaches the shell, not even the `Esc` that closes it.
  - **Double-click** selects a word: a path, `user@server:/path`, an IP or a
    web address come out whole. **Triple-click** selects the whole line,
    even if it is wrapped over several rows. Dragging afterwards extends the
    selection word by word or line by line.
  - `Shift+PgUp/PgDn` or the wheel scroll through the scrollback.
  - **Selecting while scrolling the scrollback**: when you drag above the
    first row or below the last one, the scrollback scrolls by itself and
    the selection grows. The further the mouse is, the faster it goes, and
    it keeps going even if the mouse stays still outside the window.
    Downwards it goes as far as the end.
  - The selection is tied to its text: the wheel, `Shift+PgUp/PgDn`,
    searching or new output no longer clear it. With the wheel halfway
    through a selection you can keep dragging to extend it.
  - `Shift+click` extends the selection up to the clicked point (word by
    word or line by line if it started with a double or triple click).
  - Copying gives everything selected, even the part that is not visible.
  - **The text does not move when you select it**: the terminal grid falls on
    a whole number of screen pixels and every letter is always drawn in the
    same column, selected or not. The same goes for highlighting, links,
    search matches and the recording player, which share the painting. As a
    bonus the columns are now evenly spread (some used to be one pixel wider
    than others).
  - In a full-screen program (less, vim…) there is no scrollback, so the
    screen does not scroll by itself.
  - In a connected SSH terminal, the right-click menu offers **🗗 Another
    console here** (see "Another console on the same host") and **📂 Open
    SFTP** (also in detached windows).
  - **Zoom**: the **A+** and **A−** buttons on the terminal's bar, and
    **Ctrl + wheel** over it, change that tab's font size. On changing it
    the percentage appears for a moment ("Zoom 110%") and, while it is not
    at 100%, a button with it returns to the theme's size.
  - With a remote program that uses the mouse (vim, nano, mc, htop), the
    right button is its own: with **Shift + right click** the terminal's
    menu appears, and right-clicking without Shift reminds you.
  - When a remote application uses the mouse, `Shift` gives the mouse back
    to local selection, also for the double-click. What is selected that way
    stays selected after releasing `Shift`, until you click in the
    application.
  - The shortcuts, the right button and the selection are adjusted in
    **⚙ Settings → Keyboard and mouse** (see "Command palette and shortcuts").
- On the tabs: **drag** one to move it, **double-click** to rename it (Enter
  saves, Escape cancels), middle-click to close it and **right-click** to
  duplicate it, move it to the beginning or the end, and close the others or
  the ones to its right. The name you give it is kept when the tabs are
  reopened. On an SSH terminal tab, the right-click also offers **🗗 Another
  console here** (another tab over the same connection; **Duplicate** opens
  a separate one) and **📂 Open SFTP**, like the **📂 SFTP** button: if the
  connection is still alive it reuses it and follows the terminal's folder;
  if not, it opens a new one. And **🔄 Reconnect**, which closes that tab's
  connection and opens it again in the same tab, without losing its place,
  its name or its color (a file browser goes back to the same folders): it
  is there for a host's terminals, SFTP and FTP browsers, remote desktops
  and followed files on a server, and it asks first if the session is still
  alive.
- In SFTP: a double-click enters a folder or transfers a file; `Ctrl+click`
  selects several; dragging the selection to the other pane takes it there;
  the right-click offers **💻 Open terminal here** (on the server) and
  **📋 Copy the path**.
- In a remote desktop: the keyboard and the mouse go to the remote host
  while the tab has the focus.
  - `Ctrl+V` sends the local clipboard first and waits, at most one second,
    for the remote host to have it. If there is no text in the local
    clipboard (copied files, an image), `Ctrl+V` still reaches the remote
    host.
  - The **Ctrl+Alt+Del** and **⊞ Win** buttons in the header send those
    keys, which the local system does not allow to be captured. In RDP,
    **Ctrl+Alt+End** also sends Ctrl+Alt+Del, as in the Windows client.
  - The **Type** button types the clipboard or the host's password where you
    can't paste (see "Typing where you can't paste").

### Typing where you can't paste

You can't paste on the login screen, on the lock screen or in a virtual
machine's console. The **Type** button in the header of a VNC or RDP desktop
(with the built-in client) types for you, key by key:

- **The clipboard**: the text in this computer's clipboard (a remote desktop
  with nothing copied does not clear it). With more than 200 characters, or
  with several lines, it asks first: it shows the beginning, says how long it
  takes (about 40 characters per second) and reminds you that every line break
  presses Enter. It types at most 5000 characters at a time.
- **This host's password**: the one in the vault (its own or its
  credential's) or the one you typed when opening a temporary connection. It
  is only there if there is one; with the vault locked it is offered, and
  choosing it asks you to unlock it. Put the cursor in the password field
  first. The password is not shown, nor how long it is.

It doesn't press Enter at the end: that's up to you. While it types, the
header shows how far it has got and nothing you do with the keyboard or the
mouse reaches the remote host. **Escape**, **⏹ Stop** or switching tabs
stops it, and it never leaves a key held down.

In RDP each character goes with its key in the announced layout (**⌨ ES**)
and, if it has none (accented vowels, for example), as a Unicode character.
In VNC it goes with its code and, if it takes Shift on a US keyboard, with
Shift.

### Quick connect and temporary connections

The **quick connect** box accepts `user@host[:port]`, an `ssh://…` link and
also **a whole pasted `ssh` command**:
`ssh -p 2222 -i ~/.ssh/key ana@host`. It understands `-p`, `-i`, `-l`, `-J`
and `-o Port=`, `-o User=`, `-o IdentityFile=` and `-o ProxyJump=`, and the
host's settings come out ready (with the "private key" method if it carries
`-i`).

- **The command is never run: it is only read.** The words are split the way a
  shell would with quotes and backslashes, but nothing is substituted, and
  reading stops at the first `;`, `&&`, `|`, `` ` ``, `$(…)`, redirection,
  newline or comment outside quotes.
- **What is not understood is skipped and said so** in the status bar, instead
  of failing or —worse— connecting somewhere else: unknown options, options
  GodRemote does not use, a command to run on the host, a port that is not
  valid, repeated options (the first one wins) or unclosed quotes.
- The **jump host** of `-J` is not made up: an SSH host in the tree with that
  host, port and user is looked for; if there is none, it connects **without a
  jump host** and says so.
- As the host is not in the tree, GodRemote does not offer to save the
  password in the vault when it asks for it.

**⌛ Temporary connection (not saved)…** opens a form with everything a host
has (protocol, user, authentication —a pasted key too—, port, jump hosts,
tunnels, proxy, tmux, browser…) that **connects without adding anything to the
tree**. It is on the start screen (and picks up whatever is in the quick
connect box), in the bar menu and in the command palette. And in the **New
session** form, next to **Save** and **Save and connect**, the **⌛ Temporary
connection** button connects with whatever is filled in, without saving the
host.

- It is clearly temporary: the window warns with **⏳ Not saved (not in the
  tree, not in the recent list)** and its tab carries a **⌛** before the
  name, with the explanation on hover.
- From **New session**, the connection comes out as if the host had been
  saved in the chosen folder: it takes the user, the authentication, the
  jump hosts, the keepalive, the color, tmux… from it, and that folder's
  triggers apply too. The button is there when creating a host, not when
  editing one that already exists.
- It does not go into the tree, recents, workspaces or "reopen the tabs on
  start". The password, the passphrase, the pasted key and the second factor
  you type **are only good for that connection and are forgotten when the
  tab closes**, whatever the protocol: saving them in the vault is never
  offered. The profile of its tunnelled browser is deleted with it. If the
  password in the form was wrong and you correct it when asked, the corrected
  one is used from then on: reconnecting or duplicating the tab does not send
  the wrong one again.
- What you accept or ask for separately does stay: the server key (or
  certificate) you accepted and, if you have them turned on, the automatic
  log and recording of the session.
- The **Save to the tree…** button asks for a name and a folder and turns it
  into an ordinary host; from then on its secrets do go to the vault.
- While it is open it works like any other tab: SFTP, tunnels, tunnelled
  browser, recording, broadcast, jumps through saved hosts…

### Settings

**⚙ Settings** opens a window with the categories on the left (with their
icon; hovering one shows what it contains) and the content of the chosen
one on the right, with its own scrolling:

| Category | What it contains |
|----------|------------------|
| General | Language, reopening the tabs on startup, Safeguards (the questions before pasting and closing), presentation mode, system notices, crash reports, Updates (new version notice, **Download and install it automatically** and **Check now**) and the `ssh://`, `sftp://`… links |
| Appearance | Themes and font (**🎨 Themes…**), integrated title bar (not on macOS), tabs with new output and the tree marks |
| Terminal | Local terminal, server clipboard (OSC 52), command marks and images |
| Highlighting and links | Web addresses, whether they open with one click or with `Ctrl+click`, and highlighting rules: words, IP and MAC addresses and regular expressions, each with its color |
| Keyboard and mouse | Shortcuts, the right button that pastes, copy on select, word characters and, on macOS, the Option key |
| Connections | Reconnection, keepalive, SSH agent, outbound proxy, network profiles and tunnelled browser |
| Remote desktop and X11 | RDP client, SSH library, RDP keyboard layout and graphical applications (X11) |
| Files and logs | Editor for remote files, followed files, scheduled copies and session logging |
| Vault and security | Vault locking, unlocking with the system and Bitwarden |
| Server info bar | Showing it under SSH terminals and **Choose what it shows…** (the general settings) |
| Menu | Arranging the top bar |
| Sync and backups | Import and backups, sync between your computers and shared folders |
| About | Version, edition, author, license, links, **✨ What's new in this version** and **Check for updates** |

- **Search box**: at the very top, or with `Ctrl+F` (`⌘F` on macOS) with the
  focus on the settings window. As you type, every section that matches is
  shown, grouped by category; the left column counts how many there are in
  each. Clicking a category title takes you there. Escape or the **✕**
  clear the text and go back to the previous category.
- It searches by the start of words, ignoring case and accents, in the
  current language, in the Spanish original and by synonyms ("password"
  leads to the vault, "font" to the themes). If nothing matches, it says
  "Nothing matches".
- **Numbers** (here and everywhere in the application) have **⬆/⬇** on
  their right: they can be held down to repeat, they go dim at the minimum
  and the maximum, and the value can be typed or dragged sideways. The
  mouse wheel over them does **not** change them, so they are not moved by
  accident while scrolling a window.
- The window can be resized (880×620 the first time) and remembers the
  chosen category, also between launches (the `categoria_ajustes` setting,
  per computer, not synced).

### Many tabs and integrated title bar

**When the tabs do not fit** in the row, they scroll without any scroll bar
appearing:

- with the **mouse wheel** over the row;
- with the **‹** and **›** arrows, which only appear when needed: each press
  brings the next tab fully into view and, held down, they keep scrolling;
- by dragging a tab next to an edge, while moving it.

The active tab always stays in view: when switching tabs, when opening or
closing one and when the window width changes. The button on the right
(three lines, **All tabs**) opens the list of all of them, with their state
and icon; a click jumps to the chosen one. Each tab's close cross is dimmed
until the mouse is over it.

**Integrated title bar**: it is the setting of the same name in
**⚙ Settings → Appearance → Window**. It is on by default on Windows; on
Linux it is available but off, and on macOS it is not offered. It can be
changed on the fly, without restarting. With it on:

- The window has no system title bar, and GodRemote's top bar carries
  **minimize**, **maximize/restore** and **close** (close turns red when
  the mouse is over it).
- Dragging the empty part of the bar moves the window; a double-click
  maximizes or restores it.
- The edges and the corners resize the window.
- Closing asks the same as the system close: connected sessions, unsaved
  files, etc.
- The buttons and dragging also work with a dialog open.
- It is a per-machine setting: it is not synced.

**When the window is narrow** (with or without the integrated bar), the top
bar first gets more compact, then stops showing the name "GodRemote" and,
if it still does not fit, wraps onto two rows: no button is ever hidden. In a
terminal's header and in the file browser's bars, what is on the right moves
to another row if it does not fit, and so does the browser's path. The top bar
leaves the same space above as below, so the text is centered and not stuck to
the edge of the screen or the window (also in detached windows).

### The window opens the way you left it

GodRemote remembers how the window was when you closed it, and opens the
same way:

- its **size** and **position**, and whether it was **maximized** (if so, it
  also remembers the size it had before, and goes back to it when restored);
- the **width of the tree**;
- the **collapsed folders** in the tree, including inventory and shared
  ones. Searching for a host does not change them.

It is saved half a second after the window stops changing, and on closing,
so it also works if the computer is turned off without closing GodRemote.
The first time, it opens at 1280×800 with everything expanded.

- **If yesterday's monitor is gone**, or the window would be off the screen
  or almost, it opens whole on one of the monitors you have. When that
  monitor comes back, so does the window, unless you have moved it in the
  meantime. If you left it partly off an edge on purpose, it stays that way.
- Between monitors with different scales it looks the same size, and it does
  not grow or shrink from one launch to the next.
- A second GodRemote opened at the same time appears slightly offset from the
  first, so as not to cover it, and warns you: each one saves its data whole,
  so what you change in both at the same time may be lost (the last one to save
  wins). Until you move it, the position that is remembered does not change.
- On Linux with **Wayland**, which does not tell applications where they
  are, the size and whether it was maximized are remembered, but not the
  position.
- It belongs to each computer (`ventana-principal.json`): it is not synced
  and is not included in the backup. To go back to the first time, delete
  that file with GodRemote closed.

### Tabs in their own windows

Any tab (SSH, Telnet, serial or local terminal, SFTP/FTP browser, built-in
remote desktop, remote file editor, a followed file, two compared files or
What's new) can be moved to a window of its own, with the same connection
and without reconnecting:

- **Detach**: right-click the tab → **Detach into a window**, the palette
  command **Detach the tab into a window**, or drag the tab out of the bar
  ("Drop it to open it in a window of its own" appears and the window opens
  where you drop it).
- Everything in the tab works inside: keyboard, clipboard, shortcuts and
  snippets, the right-click menu, search, the server bar, broadcast,
  recording and logging. When the window is resized, the terminal and the
  remote desktop adapt. Detaching a terminal keeps its columns, so that
  nothing already written is cut.
- The title is the tab's, with 🔔 or ❗ if there is a notice, and the folder's
  or host's color goes under its bar. If the integrated title bar is on,
  they use it too.
- **⬅ Back to the main window** (in its bar or in the palette) puts it back
  at the end of the tab bar. **Closing the window closes the tab**, with the
  usual question if a session is connected.
- In the main window, detached tabs are not shown in the row or in the split
  view; in **All tabs** they appear as "(in another window)" and clicking
  them brings their window to the front.
- "Reopen the tabs on startup" and workspaces remember which tabs were
  detached, and where each host's window was is remembered
  (`ventanas.json`).
- The "X server" tab cannot be detached: to have each application in its
  own window there is "each in its own window" in the X server settings.

### Command palette and shortcuts

**Ctrl+Shift+P** opens a search box over everything that can be opened: open
tabs, hosts in the tree (by name, folder, user, address or `#tag`), snippets,
tunnels, workspaces, the latest commands in the history of the active tab's
host, and actions (local terminal, split view, broadcast, settings…). Type
part of the name (several words, without accents, or some of its letters,
skipping others: "prd" finds "producción"), choose with the arrow keys, and
Enter opens it. Open tabs and tunnels are also found by the `#tag` of their
host, and "New host…", as "new session". If what you choose opens a window or
a panel to type in, the keyboard goes there; if not, it goes back to the
terminal.

| Default shortcut | Action |
|------------------|--------|
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+Tab` · `Ctrl+PgDn` | Next tab |
| `Ctrl+Shift+Tab` · `Ctrl+PgUp` | Previous tab |
| `Ctrl+Shift+T` | New local terminal |
| `Ctrl+Shift+W` | Close the tab |
| `Ctrl+Shift+Z` | Reopen the last closed tab |
| `Ctrl+Shift+N` | Another console on the same host (with the focus in an SSH terminal) |
| `Ctrl+Shift+F` | Search in the terminal |
| `Ctrl+Shift+A` | Activity panel |
| `Ctrl+Shift+M` | Presentation mode (hide names, users and addresses) |
| `Ctrl+Shift+⬆` / `Ctrl+Shift+⬇` | Go to the terminal's previous / next prompt (see "Moving between commands") |
| `Ctrl+C` · `Ctrl+Shift+C` · `Ctrl+Insert` | Copy the selection in the terminal (macOS: `Cmd+C`) |
| `Ctrl+V` · `Ctrl+Shift+V` · `Shift+Insert` | Paste in the terminal (macOS: `Cmd+V`) |

The default ones include Shift or a key the shell does not use with Ctrl:
`Ctrl+W`, `Ctrl+T` and the shell's other combinations still reach the
terminal.

**Reopen the last closed tab.** `Ctrl+Shift+Z` opens the last tab that was
closed again, **in its place and with its name and color**. The last **five**
are remembered, from the most recent to the oldest; the action is also in the
palette and among the commands that can be put in the menu bar, and its
shortcut is changed under **⚙ Settings → Keyboard and mouse → Keyboard
shortcuts** ("Reopen the closed tab"). It works for terminals, file browsers
(SFTP and FTP, which go back to their folders), remote desktops and followed
files (from their end). Temporary and quick connections are **not** reopened
(they are not in the tree), nor is a remote file editor, a comparison of
files, What's new or a container shell. None of this is written to disk:
when GodRemote closes, none is left.

**⚙ Settings → Keyboard and mouse → Keyboard shortcuts** shows each action with its
combinations:

- **Change…** waits for the next combination and replaces the ones the
  action has; Esc cancels.
- **➕** adds another combination and **×** removes one.
- **Reset** goes back to that action's defaults; **Reset all**, to those of
  all of them.

The actions under **Across the application** work with the focus anywhere,
also in a remote desktop (which then does not receive them). The
**Application shortcuts (command palette and tabs)** switch turns them all
off. Those under **In the terminal (when it has the focus)** only act with
the focus in a terminal and do not depend on that switch; the prompt ones
only act on its normal screen (in vim or less the key still belongs to the
program).

Combinations that are not accepted:

- one that another action or a snippet already has;
- `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+Insert`, `Shift+Insert` or
  `Shift+Del`, except for copy or paste, because the system turns them into
  copy and paste.

If you assign a combination the terminal uses (`Ctrl+W` deletes the word in
bash, `Ctrl+D`, `Alt+letter`, `F1–F12`…), you are warned and it is marked
with ⚠: from then on it no longer reaches the program on the server.

To close tabs with `Ctrl+W`, as in browsers, without losing `Ctrl+W` in
bash: when assigning it, press the combination with the **right-hand Ctrl**.
"Right Ctrl+W" only acts with that Ctrl, and `Ctrl+W` with the left one
still reaches the terminal. Snippets also accept the right-hand Ctrl.

The palette, the menus and the tooltips show the assigned shortcuts. They
are saved in `settings.json` (key `teclado`) and travel with sync.

The same category, **⚙ Settings → Keyboard and mouse**, has three more options:

- **Right-click pastes in the terminal** (off by default): it pastes as in
  PuTTY, with the multi-line warning, and the terminal's menu moves to
  **Ctrl+right-click**. If the program on the server uses the mouse (htop,
  mc…), the right button is still its own; with Shift, it goes back to the
  terminal.
- **Copy on select in the terminal** (off by default): when you release the
  mouse, or after a double or triple click, the selection is copied to the
  clipboard.
- **Word characters (double-click)**: the ones that count as part of a word
  besides letters and digits. By default they are `-#%&+,./:=?@\_~`, GNOME
  Terminal's plus the colon (Windows Terminal does the opposite and breaks
  at `/ . :`). A `.`, `,`, `:` or `?` at the end of a word is left out
  unless you click on it: `fichero.rs:42:` gives `fichero.rs:42`.

**The Option key on macOS.** By default it types the layout's characters,
like Terminal.app and iTerm2. On a Spanish Mac: Option+2 = @, Option+3 = #,
Option+1 = |, Option+º = \, Option+ç = }…

- It works in the terminal, in text fields and in RDP and VNC remote
  desktops. In those, the character arrives as text and the remote host
  types it with its own layout.
- Meanwhile, no shortcut with Alt (the application's, the terminal's or the
  snippets') acts on Option+letter, digit, sign or space. If you assign one
  like that in **⚙ Settings → Keyboard and mouse**, a ⚠ warning appears.
- The **Option key (macOS)** setting, shown only on macOS, offers **Types
  characters (@, #, €…)** (the default) or **Works as Meta (Esc+key)**, for
  Emacs and bash shortcuts: Option+b sends `Esc b` and Option+. sends
  `Esc .`. It belongs to each computer and is not synced (key
  `tecla_opcion`).

On Windows and Linux, **AltGr** types its characters (`@ # € [ ] { } \ |`)
in the terminal without any default shortcut intercepting it, and **Alt** is
Meta: Alt+letter, Alt+. and Alt+digit send Esc and the key.

### Top bar menu

In **⚙ Settings → Menu**, **Arrange the top bar** shows the top bar as a tree
you can change; the bar updates at once.

- **Dragging** an item moves it (a line marks where it lands); dropping it
  on a group puts it inside and dragging it out takes it out.
- Each row's checkbox shows or hides it. What is hidden is still in the
  command palette (Ctrl+Shift+P).
- **➕ New group…** creates a menu with a name and, optionally, an icon. A
  group inside another is a submenu (up to 4 levels). For example, a
  "Settings" group with Themes, Settings and Tools inside.
- **➕ Action…** adds any palette action (split view, lock the vault,
  **ℹ About**, new snippet…), with a search box; **➕ Separator** adds a
  line. "ℹ About" is no longer in **🛠 Tools** by default: it lives in
  **⚙ Settings → About**, and a saved bar that has it keeps working.
- Right-click a row to move it up or down, take it out of its group, put it
  in another, hide it, change its name or icon and delete it. Built-in
  buttons cannot be deleted, only hidden.
- **Reset** goes back to the default bar.
- **⚙ Settings** cannot be hidden: if it ends up in a hidden group, it shows
  at the end of the bar.
- Inside a group, buttons with a drop-down (Folder, Local terminal,
  Snippets, Tools, Workspaces, Vault) open as submenus, and actions show
  their shortcut.
- Group names are yours and are not translated. It is saved in the settings
  and travels with sync; as long as it is not touched, each version's
  default bar is used.

### Opening from outside: ssh:// links and the command line

GodRemote can be opened from the command line or from a link (in a web
page, a document or another application). Each target opens a tab:

```bash
godremote ssh://ana@server:2222          # also sftp://, rdp://, vnc:// and telnet://
godremote sftp://ana@server/srv/www      # SFTP in that folder (/~/… is relative to the home folder)
godremote ssh ana@server[:port]          # the same, typed; also sftp, rdp, vnc and telnet
godremote --open "Production/web-01"     # a saved host: by its name, its path or its identifier (also --abrir)
godremote --workspace "On call"          # a saved workspace (also --espacio)
godremote --help                         # (or --ayuda) the help; --version, the version
```

- **Links**: before connecting you are asked "Request to open a link:
  connect?". The address is shown rebuilt from what was checked, in full,
  with the protocol, host, port, user and folder each on its own line. The
  focus goes to "Cancel" and Escape cancels.
  - If the host matches a saved one (same host and, if the link gives them,
    same port and user), you are told which one and its settings are used:
    user, authentication and jump hosts. Otherwise it is a quick connection
    with nothing saved.
  - Any password carried by the link is ignored, and you are told; so are
    its parameters.
- **What is typed** (`godremote ssh …`, `--open`) opens without asking. If an
  SSH or SFTP target has no user and there is no saved host, you are asked
  "Which user?". Everything goes through the same path as quick connect and
  double-click, so it counts in "🕘 Recent".
- **Single window**: if GodRemote is already open with the same data folder,
  the new invocation hands it the targets and exits; the open window opens
  the tabs and asks the system for attention. It is turned off in
  **⚙ Settings → General → ssh://, sftp://… links and command line → Open links in the
  window that is already open** (on by default). `godremote` without targets
  opens another window, as always.
- **Registering the links with the system** (in that same section): **Use
  GodRemote for ssh://, sftp://… links** makes the system open the five
  schemes with GodRemote, only for your user and without administrator
  rights. **Stop using it** undoes only what GodRemote registered. Below,
  you can see who opens them now.
  - On Linux it uses `xdg-mime` (`xdg-utils` package). With the `.deb` it
    uses its own `.desktop`, which already declares the schemes; from the
    `.tar.gz` or your own build it first writes
    `~/.local/share/applications/<program>-enlaces.desktop`.
  - On Windows it writes to `HKEY_CURRENT_USER\Software\Classes\<scheme>`.
- **Arguments that are not understood**: a message and exit code 2, without
  opening anything. If there is no console to read it, it also appears in a
  dialog box.

### Safeguards

- **Pasting several lines**: before sending them, the terminal shows what is
  on the clipboard and asks (Enter pastes, Esc cancels). In a shell each
  line runs as it arrives, so a wrong paste can be costly.
- **Closing with live sessions**: when you close a connected tab (or several
  at once, or the application itself with sessions or tunnels running) you
  are asked first. The focus goes to "Cancel": one keypress too many closes
  nothing. A tab that is still connecting closes without asking and cuts the
  attempt.
- **Closing with files not uploaded**: if you have saved something in your
  editor that has not reached the server, closing the tab or the application
  asks first and tells you which folder the copy stays in.
- **One question at a time**: the ones that come up on their own (a
  connection's password, a new server's fingerprint, a key that has changed…)
  come up one by one. The one on screen stays and the new one waits. Enter and
  Escape belong only to the one on top. And they do not interrupt what you are
  typing somewhere else (a host's form, a `sudo` in the terminal): they wait
  until you stop for a second, or until you press Enter, Escape, Tab or a
  mouse button.
- **Color per folder**: a color is chosen in the settings of a folder (or of
  a host), or with right-click → **Color** in the tree; its tabs show it
  under the title and in a strip above the terminal, and the tree marks it
  next to the name (see "Tree: drag, colors and marks"). Red for
  production, for example. Under the tab and above the terminal it is
  darkened or lightened just enough to stand out from the background (a
  3:1 contrast).

The first two questions can be turned off in **⚙ Settings → General →
Safeguards**; the one about files not uploaded cannot.

### Presentation mode

A switch that **hides host names, user names, folder names and IP addresses
everywhere in the interface**, showing them as `host-1`, `user-1`, `folder-1`
and `10.0.0.1`. For sharing your screen in a meeting, recording a video, or
sending a screenshot when asking for help.

The mapping **is stable** for as long as GodRemote is open: the same host
always shows up as the same `host-3`, even if you turn the mode off and on
again, so you can keep talking about "host-3" for the whole meeting. A host
and its address get **the same number**: `host-3` connects to `10.0.0.3`. A
hidden address still looks like an address (`10.0.0.3`, `fd00::3`) so
nothing shifts around, and `localhost`, `127.0.0.1` and `::1` are left
alone — they don't say who anyone is.

**Four ways to turn it on and off**, because you almost always have to do
it with the screen already shared:

- **Ctrl+Shift+M** (rebindable in ⚙ Settings → Keyboard and mouse).
- A button in the top bar, if you add it in **⚙ Settings → Menu**.
- **⚙ Settings → General → Presentation mode**.
- Clicking the **🕶 Presentation mode** notice that, while it is on, shows
  up in yellow at the far right of the status bar. That notice is always
  visible on purpose: nobody should work for an hour believing the names
  they see are the real ones.

**What gets hidden**: everything GodRemote paints. The tree (with recents,
favorites and views), the tabs — their title, the one you gave them, their
menu and their tooltip — in the main window, in the split view or detached,
the status bar, the notices, desktop ones included, the questions when
connecting (the password, a server that is unknown or whose key has changed;
the fingerprints are not hidden), the lines GodRemote writes in the terminal
("Connecting to…", an error), the server info bar with its panels, the file
browser, followed, compared and watched files, scheduled copies, tunnels, the
tunnelled browser, Wake-on-LAN, containers, the activity panel and the status
dashboard, a command across several hosts, the "Connect to all" list, the
preview in "Create several from a list…", the drop-downs for choosing a host,
the command history, snippets, triggers, workspaces, shared folders,
inventories, sync, vault credentials, KeePass and Bitwarden entries, the
settings and the diagnostics window.

What is not a host gets its own word: `credential-1`, `view-1`, `workspace-1`,
`tab-1`. Tags are not shown, because they can say anything. The command
palette and the host drop-downs show hidden rows but **still search by the
real names**: you type the real name and the hidden row comes up.

**Host notes are not shown**, because some people write passwords in them:
hovering says "It has notes", the tab and "View notes" say "They are not
shown in presentation mode.", and in the host's form you have to click
**Show**. Searching in them still works.

**What is not hidden, and worth knowing:**

- **What the server writes in the terminal.** If it puts its name in the
  `prompt`, the server wrote that; hiding it would mean rewriting the terminal
  screen. The same goes for the output of a command on several hosts and for
  the content of an open or followed file. GodRemote's own lines are hidden if
  the mode was on when they were written; the session log and the `.cast`
  recording get them with the real names. While it is on, the rules that
  highlight IP and MAC addresses stop painting them, so as not to point them
  out (a regular expression of yours that looks for them keeps painting).
- **The names of files, containers and images**: they are content. If one
  contains a known name (`web-01.conf`, `/home/ana`), that part is hidden.
- **What gets copied to the clipboard**: "Copy as ssh command", a host's
  notes, copying a panel of the server bar, "Copy what is known about it" in
  the status dashboard, copying the diagnostics report. There you want the
  real data.
- **What gets written to a file**: the session log, `.cast` recordings, the
  command history, the exported diagnostics report and the settings. The
  report has its own "Hide names and addresses" checkbox for when you send
  it to someone else.
- **The field you are typing in.** Fields with a name, an address or a path (a
  host's form, tunnels, settings…) stay hidden until you click them; then the
  real value shows up, which is what you edit, and it is hidden again when you
  leave. Renaming a tab starts with an empty field: leaving it empty changes
  nothing. What you type in quick connect, in the tree's search box, in the
  palette or in "Create several from a list…" is visible.
- **The network profile name** in the 🌐 piece of the status bar: that is
  where you are connecting *from* (office, home), not a server, and during
  a demo it is useful to know which way out you are using. If it contains the
  name of a host or a folder in the tree, that part is hidden.

**Connecting always uses the real data**: presentation mode is about the
screen, not about the data. The tree, the settings and the vault don't
change, and an automated test pins that down.

The setting **is saved** on exit, so a recording doesn't end up exposed if
you have to restart mid-meeting (leaving it on by accident is noticeable,
because the status-bar notice stays). It is **not synchronized** between
machines: it depends on which screen is being shared.

### Connection diagnostics

When a host does not connect, **🩺 Test connection…** goes through the
connection step by step, like an `ssh -vvv` but readable: it says where it
fails, what that usually means and what to try. It does not open any tab.
It is in three places:

- the host's context menu in the tree (also in inventory folders);
- its settings, which tests whatever is typed there, password or key
  included, without saving it;
- **🩺 Diagnose**, next to the error message of a tab (terminal, SFTP or
  FTP browser, or remote desktop) that could not connect.

**▶ Start** runs it, **⟳ Run again** runs it again and **⏹ Stop** stops it.
Each step shows its result (✔, ⚠ or ✖), how long it took and what was seen:

- **Resolved configuration**: address, port, user, authentication (whether
  the password or the passphrase is in the vault or comes from KeePass or
  Bitwarden), jump hosts, outbound proxy and whether old SSH algorithms are
  allowed. Inherited values say which folder they come from.
- **DNS**: all the addresses of the name.
- **TCP**: each address in order until one answers. It tells *refused*
  (nothing is listening on that port), *no answer* (there is no route) and
  *timed out* apart.
- **Outbound proxy**, if there is one: DNS and TCP to the proxy, and whether
  it opens the way.
- **Jump hosts**: each one with the same steps, through the previous one.
- **SSH and SFTP**:
  - the version the server announces;
  - the negotiated algorithms (key exchange, host key, cipher, MAC,
    compression), marking the old ones; if there are none in common, what
    the server offers and whether allowing the old ones fixes it;
  - the server's key and its fingerprint against `known_hosts`: matches,
    new, changed (with the saved one and what to do) or revoked
    (`@revoked`);
  - the authentication methods it accepts and, if asked, the
    authentication;
  - finally, it opens a channel and runs `true` (in SFTP, it asks for the
    `sftp` subsystem).
- **Telnet**: the first thing the server sends.
- **VNC**: RFB version, security types and which one GodRemote would use.
- **RDP**: the X.224 negotiation (which protocol the server chooses, whether
  it requires NLA, whether it still accepts standard security without TLS)
  and, with the built-in client, the TLS certificate and its fingerprint
  against the saved one.
- **Serial**: that the port exists and can be opened.
- **FTP and FTPS** (full edition only; in the hardened one, a step says it
  has no FTP):
  - the server's greeting;
  - encryption: **Encryption (AUTH TLS)** in explicit FTPS (if the server
    does not support it, it fails with the advice not to switch to
    "Unencrypted") or **TLS (implicit FTPS)**; unencrypted, a warning;
  - the **TLS certificate**: if it is signed by a known authority for that
    name, it is fine; if not, its fingerprint against the saved one (new,
    matches or changed, with both fingerprints);
  - encryption of the data channels and the **Server features (FEAT)**,
    with what anything missing means;
  - with authentication: the login (or the anonymous one), the **Initial
    folder** and a listing in passive mode, also through jump hosts.

**Test authentication too** (in SSH, SFTP, FTP and hosts with jump hosts) starts
unchecked, because it may ask for a second factor or count as a failed
attempt on the server.

- **Checked**: it uses the credentials like a normal connection (vault,
  agent, KeePass, Bitwarden, TOTP) and makes a single attempt. If the
  server's key (or the FTPS certificate) is new, you are asked and it is
  saved, as when connecting. With unencrypted FTP, the password is only sent
  if **Don't warn again for this host** was chosen when connecting.
- **Unchecked**: a new key is accepted for the test only, without saving
  it, and nothing but the user is sent. To get through a jump host you have
  to authenticate on it: without the checkbox only the first one is reached.

**📋 Copy** and **💾 Export report…** give the report as text, with the
GodRemote version, the edition, the operating system and all the steps.

- It never carries passwords, keys, passphrases or codes, nor anything from
  the vault. Of a Bitwarden entry, only its name (and when hiding, not even
  that).
- **Hide names and addresses** (checked to begin with) replaces host names,
  IP addresses, users, folders and personal paths with placeholders
  (`host-1`, `ip-1`, `user-1`, `folder-1`, `path-1`), always the same one for
  the same value, and leaves out what the server itself writes.

Only the configured address and port of the host and those of its jump
hosts are tested: it does not scan ports or networks.

### Waking a powered-off host (Wake-on-LAN)

In the host's form, the **Power on (Wake-on-LAN)** section has a **MAC
address** field (optional) and, if needed, the **Destination address** and the
**Port** (by default, the local network's general broadcast and port 9).

- The host's right-click menu offers **💡 Power on (Wake-on-LAN)**, which sends
  the magic packet and says where it sent it. Without a MAC address the entry
  is disabled and explains why.
- **There is no answer**: the packet going out does not mean the host boots, so
  GodRemote only says "packet sent". It then tries the port of the host's
  protocol every 5 seconds, for up to three minutes, and says when it answers
  or when it gives up.
- The MAC is accepted with ":", with "-" or with no separators. The packet is
  only sent to **broadcast or local-network addresses**: nothing is sent to an
  address on the Internet, and it says why.
- The MAC address does travel in shared folders (it is a detail of the host and
  the packet only goes out when you ask for it); the destination address and
  the port do not: with those, whoever publishes would choose where you send a
  packet.

### Commands on connect and running on several hosts

- **Commands on connect**: in an SSH host's settings (Advanced) you write
  the commands that should be typed automatically as soon as the shell has
  finished its greeting, also when reconnecting (with tmux, only when the
  session has just been created; see "tmux: back to the same session after
  a drop"). They accept the snippet variables (`{{host}}`, `{{user}}`,
  `{{name}}`, `{{date}}`…).
- **Run on several hosts**: right-click a folder (or a saved view) →
  **▶ Run a command on its hosts…** (or from the palette). You choose the
  SSH hosts, type the command (or start from a snippet) and GodRemote runs it
  on all of them, a few at a time, showing the output, the exit code and the
  time taken for each one. You can cancel, copy the output of one or of all
  of them, and save it to a file. With more than one host, one more
  confirmation is requested.
- **Group identical outputs**, in the results window, puts together the
  hosts that gave the same output with the same exit code (when comparing,
  only trailing spaces and empty lines at the end are ignored). Each group
  appears once, from the largest to the smallest, with how many hosts and
  which ones form it; the largest is marked "(majority)". For the others you
  see the lines added (+, in green) and removed (−, in red) compared with the
  majority, or **Show the whole output**; if they are too large to compare,
  you are told and they are shown whole. Hosts that did not connect or timed
  out form groups by reason. With the option checked, **Copy all** and
  **Save all…** produce the grouped report. By default the view is still
  ungrouped.

### Connecting to every host in a folder

Right-click a folder → **🔌 Connect to all (8)…**: a list with checkboxes,
and everything opened in one go. It is also in the menu of a **saved view**
and in the menu of **inventory** and **shared** folders. The number includes
the hosts in subfolders; if there are none at all, the entry does not
appear.

- **The list** shows each host's name, subfolder and address. In a view, a
  host that is there only because of its notes says "in the notes". The ones
  that open in a tab (SSH, Telnet, serial, RDP, VNC, SFTP and FTP) come
  checked; the ones that open another program (RDP with the system's client)
  come unchecked and say so. **All** and **None** check and uncheck them at
  once.
- The ones marked **already connected** are reused: no second tab is opened.
- **Lay them out as tiles** spreads them over the split view. Only terminals
  go there and 16 fit; the rest stay in their tabs. If fewer than two are
  left in the end, the view you had before comes back.
- **Type in all of them at once** turns broadcast on **once they have
  finished connecting**, and only in the ones that got in. It always starts
  unchecked. You turn it off like any other broadcast.
- The button says how many there are: **Connect to 8**. From 20 on, it asks
  again.

**They go four at a time**: the next one does not start until one gets in or
fails. An SSH server that accepts the connection and then says nothing fails
after 30 seconds. Any other that neither gets in nor fails is given a minute,
not counting the time you take to answer a question; after that it counts as
one that did not get in and the rest go on (its tab keeps trying). One that
you fix in its tab before the batch ends counts like the rest, also for typing
in all of them at once.

If the vault is locked, you are asked for it once before starting. Whatever
each host asks (password, fingerprint, code, and the password of an RDP that
opens in another program) comes up one at a time: the question on screen stays
and the next one waits. If several go through the same new jump host, you are
asked about its key once and the answer holds for all of them, also if it is
no.

**You can stop it** at any moment: in **⏱ Activity**, which shows how many
are done, and in the question itself while there is one on screen. The ones
that already got in stay open, the ones halfway through are closed and no
more are started.

At the end there is **a single notice** saying which ones did not get in. In
**⏱ Activity**, **➡ Go** takes you to the first of those tabs. Connecting to
a whole folder does not change "🕘 Recent".

### Creating several hosts from a list

Right-click the tree's empty space (for the root) or a folder → **➕ Create
several from a list…**. The list is pasted at the top, **one host per line**;
each line can be:

- `user@host:port` (the port is optional), or a bare host;
- a **whole `ssh` command**, just as it is copied from somewhere else
  (`ssh -p 2222 -i ~/.ssh/key ana@web-01`, with `-J` for the jump host): it is
  read by the same parser as quick connect, and **it is only read, never
  run**;
- a **CSV row**, separated by commas, semicolons or tabs. If the first line is
  a header, the names `name, host, user, port, tags, protocol, key, notes` are
  understood (and their Spanish equivalents); with no header, that same order
  is assumed.

Empty lines and lines starting with `#` are skipped.

Below you pick **what is common to all of them**: *Folder*, *Protocol*, *User*
(for the lines that do not bring one), *Authentication*, *Tags*, *Repeated*
(skip them or create them anyway) and *Color for their tabs*. **Whatever the
line brings wins over that**: a `root@` in the host beats the column's user,
and it says so.

The **preview** shows, line by line, which host would come out (`name ·
PROTOCOL · user@host:port`), what was not understood (in red), what is already
in the tree or repeated inside the list itself (with the path of the one that
exists) and the odd warnings. Each row has its checkbox and its 🗑 to remove
it. **Nothing is created until you press ➕ Create N host(s)**; **Cancel**
closes without touching the tree.

The pasted list is bounded: at most a million characters, 5000 lines, 500
hosts and 1000 characters per line; whatever goes beyond that is left out and
it says so.

### Copying a host as an ssh command

Right-click a host → **📋 Copy as ssh command**. It leaves on the clipboard
the command that leads to that host, with whatever it inherits from its
folder: port (`-p`) if it is not the usual one, key file (`-i`), jump host
(`-J`), agent forwarding (`-A`), X11 (`-X`) and the tunnels (`-L`, `-R`,
`-D`).

```
ssh -p 2222 -i ~/.ssh/production_key ana@10.0.0.1
ssh -J ana@bastion.example.org root@internal
```

It is the exact inverse of quick connect: what is copied can be pasted back
(into quick connect or into the list above) and the same host comes out.

**It never carries the password or anything from the vault** (nor from KeePass
or Bitwarden), and it says so when copying; the key file's *path* does go,
because it is a path. It also warns about what does not fit in an `ssh`
command: a key pasted into the vault, the SSH agent, the commands sent on
connect, the permission for old SSH algorithms, chained jump hosts (pasting
it back only recovers the first one) or the outbound proxy. If the host is
not SSH or SFTP (RDP, VNC, Telnet, serial, FTP) it copies nothing
misleading: it says it cannot be written as an `ssh` command.

### Tree: drag, colors and marks

- **Dragging**: a host or a folder can be carried with the mouse:
  - onto another folder, which is highlighted;
  - between two items, where a line shows where it will land (this also
    changes the order inside a folder);
  - onto the empty space at the bottom of the tree, which puts it at the end
    of the root.

  If you hold the pointer over a closed folder for a moment, it opens. Near
  the top or bottom edge, the tree scrolls by itself. **Escape** cancels.
  Nothing is dragged while the search box is in use. It is saved and synced
  just like **Move to** (the order too), with the same rules:
  - what is in a shared folder and what an inventory folder generates does
    not move;
  - nothing is dropped inside those folders, and dropping shows the same
    warning;
  - a folder cannot go inside itself or one of its subfolders.
- **Colors**: folders with a color carry a square before the name, hollow if
  the color comes from a folder above. Hosts carry a dot with their color
  or, if they have none, with that of the nearest folder that has one. It is
  the same color that marks their tabs, and open tabs change at once.
  - Quick: right-click → **Color** → **Red**, **Orange**, **Yellow**,
    **Green**, **Blue**, **Purple**, **Gray** or **No color**.
  - In the folder's settings: **✏ Edit folder… → Values for the hosts in
    this folder → Mark the tabs of these hosts with a color**.
  - In the host's settings: **Terminal: tab color, bar and background →
    Custom color for its tab**; for RDP, VNC, SFTP and FTP, in the **Color**
    section.
  - Any other color can also be chosen in the settings.
  - The color travels with sync and in shared folders.
- **Marks**: before the name of anything that is not SSH there is a small
  label with its protocol (**RDP**, **VNC**, **FTP**, **SFTP**, **Telnet**,
  **Serial**). Hosts that connect through jump hosts, their own or their
  folder's, carry **»**.
  - Hovering shows "Via jump host: bastion ➡ internal", with the full path,
    including the jump hosts each jump host needs. If the jump hosts come
    from the folder, below it says which one: Jump hosts from folder
    “Production”.
  - The marks are turned off in **⚙ Settings → Appearance → Host tree → Mark the protocol
    and the hosts that connect via a jump host in the tree**. This setting
    is synced.
- Host and folder names that do not fit are cut with "…" and shown whole
  when hovering.

### Notes on a host

The **Notes** field in a host's settings is for whatever you need to
remember about it: who runs it, which rack it is in, who to tell before
restarting it. You don't have to open the settings to read them:

- **Hovering** over the host in the tree shows the first two lines, at the
  end of the tooltip ("Notes: …").
- **In its tab**: the header of the terminal, the desktop or the SFTP pane
  carries a 📃 icon if the host has notes. Hovering over it shows them whole,
  with scrolling if they are long and with **📋 Copy**. If you click it they
  stay open, and you can keep typing in the terminal with them in front;
  they close when you click the icon again, click elsewhere or press
  **Escape**. It works the same in the split view and in a detached tab.
- **📃 View notes**, in the host's menu in the tree, opens them in a window
  to read, with **✏ Edit…** if its settings can be changed. This is how to
  read the notes of the hosts in a shared or inventory folder. It only
  appears if there are notes.
- **When searching**: words are also searched in them, in the tree, in saved
  views and in the other host lists. A host that shows up only because of
  its notes says so: "in the notes".

You always read the notes the host has now, even if you change them with its
tab open. In [presentation mode](#presentation-mode) they are not shown: you
are only told that there are some.

### Favorites, recent, tags and saved views

- **Tags**: in the host's settings, the **Tags** field (separated by commas
  or spaces: `production, db`). Below it, the tags already used in the tree
  are offered as `#tag` buttons; if you are typing the start of one, only
  those that start that way. A tag has no spaces (they become hyphens).
- **Folder tags**: in **✏ Edit folder… → Values for the hosts in this folder
  → Tags**. All its hosts and subfolders carry them, in addition to their
  own, and the host's settings show "From the folder 'X': #…". Hovering over
  a host in the tree shows its tags ("Tags: #web #production"), and over a
  folder, the ones it gives ("Tags for its hosts: …").
- **Favorites**: right-click a host → **⭐ Add to favorites** / **Remove from
  favorites**, or the **⭐ Favorite** checkbox in its settings. They appear
  above the tree in the collapsible **⭐ Favorites** section, with a ⭐ after
  the name. A double-click connects, as in the tree, and the menu is the
  same.
- **Recent**: the **🕘 Recent** section keeps the last 10 connections, with
  no repeats and the most recent first. It includes quick connections (only
  the target, never the password), with the menu **Connect**, **➕ Save as a
  host…** and **Remove from recent**. Right-click the header: **Clear the
  recent list**. Reopening the tabs from last time does not count as recent.
- **Tree search box**: plain words are searched in the name, address, user,
  folder, tags and notes; a host that shows up only because of its notes
  says "in the notes" next to it. `#tag` requires that whole tag, its own or
  inherited from its folder. Conditions add up (all of them must match), and
  case and accents do not matter: `#production web`. Typing `#` offers the
  tags that complete what you typed. The help is behind the **?** button
  next to it: click it to see it, click elsewhere to close it.
- **The same search everywhere**: wherever you choose a host from a list
  (jump hosts, tunnels, scheduled copies, watched files, triggers, command
  history and the Proxmox node), the drop-down has a search box. Just open
  it and type; the arrow keys move the highlight, Enter chooses and Escape
  closes it. Each row shows the name and, dimmed, the folder, `user@host`
  and the tags. The left pane of the SFTP browser, the status dashboard's
  filter, **Vault credential** and the KeePass entries search the same way,
  the last one with the tags of the database itself. The command palette has
  its own approximate search: it does not look in the notes, and with `#tag`
  it finds hosts (each one shows its tags on its line), their open tabs and
  their tunnels.
- **Saved views** ("dynamic folders"): they are created with the **💾**
  button next to the search box (it saves the current search) or by
  right-clicking the empty space in the tree → **🔎 New view…**. They appear
  above the tree as "🔎 Name (n)" and fill themselves with the hosts that
  match the search, whatever folder they are in (a plain word also matches
  if it is in the folder's name or in the notes, and a host that matches only
  because of its notes says so). The ones you saved with 0.15 or earlier still
  gather the same hosts as there, without looking in the folders or in the
  notes, and say so on hover: change it in **✏ Edit view…**, with the **Also
  search in folders and notes** checkbox. The hosts are not moved and nothing
  can be created inside a view. Right-click a view: **🔌 Connect to all (n)…**,
  **▶ Run a command on its hosts…**, **📊 Status dashboard**, **✏ Edit view…**
  (name, search and where it looks) and **🗑 Delete view…**.
- Tags, favorites and views travel with sync and are included in the
  backup; the recent list belongs to each computer.

### Folders that give values to their hosts

Right-click a folder → **Edit folder…** lets you define, for the hosts it
contains (and those in its subfolders):

- the **user** and the **terminal background**, which apply to the hosts
  that do not have their own;
- the **authentication** (with its password or passphrase in the vault, in
  a saved vault credential, in KeePass or in Bitwarden) and the **jump
  hosts**, used by the hosts that select "the one from the folder" in their
  settings (new hosts select it automatically);
- the **tags**, which are added to each host's own;
- **tmux on its SSH hosts** (see "tmux: back to the same session after a
  drop");
- the **keepalive** (see "Keeping the connection alive (keepalive)");
- the **permission for old SSH algorithms** (see "Old switches and
  routers");
- turning off the **info bar** on all of them;
- the **color** their tabs and their tree rows are marked with.

Each host's settings show what it inherits and from which folder. If a
subfolder defines a value, it takes precedence over that of the folder
above.

### Inventory folders (Ansible, clouds and Proxmox)

Their hosts come from an external source and update themselves. They are
created with the arrow next to **📁 Folder** → **🗄 Inventory folder…**, by
right-clicking the tree → **🗄 New inventory folder…** (on the empty space)
or **🗄 New inventory subfolder…** (on a folder), or from the palette ("New
inventory folder").

**Sources:**

- **Ansible inventory**. GodRemote reads an INI or YAML file by itself,
  without needing Ansible. It understands ranges (`web[01:10]`, `db-[a:c]`,
  `[1:9:2]`), `:children`, `:vars` and inherited group variables, with the
  same precedence as Ansible.
  - Groups become subfolders and tags: each host appears only once, in its
    most specific group, and carries all its groups as tags.
  - Of the variables, `ansible_host`, `ansible_port`, `ansible_user` and
    `ansible_ssh_private_key_file` are used.
  - A directory, a dynamic inventory or a plugin configuration is read with
    `ansible-inventory --list`, if it is installed. With "Read it with
    ansible-inventory" a file is read that way too, and then `group_vars`
    and `host_vars` count.
- **AWS, Azure and Google Cloud**. The official tool is used, already
  installed and signed in on this computer (`aws ec2 describe-instances`,
  `az vm list -d`, `gcloud compute instances list`). GodRemote does not
  store cloud credentials or talk to their APIs.
  - Options: profile and region (AWS), subscription and resource group
    (Azure), project (Google Cloud).
  - You choose the public or the private address; if a machine does not have
    it, the other one is used. Stopped machines are shown dimmed or not
    shown, as you choose.
  - Cloud tags become tags (`key=value`) and Windows machines are opened
    over RDP.
- **Proxmox**. `pvesh get /cluster/resources` is run over SSH on a node that
  is already in the tree. If requested, the address is asked of the guest
  agent of each running machine (and of each container); if it does not
  give one, its name is used as the address. If the node rejects the saved
  password, automatic updates do not send it again, as that could lock the
  account: change it or press **🔄 Update now**.

**The window** has the name, the source and its options, the **User** for
its hosts and how often it is updated ("by hand" or "every N minutes, while
the application is open"), and it shows the exact command that is run.

- **Status**: **🔄 Update now** is in the window, in the folder's menu and on
  the first line inside it. That line says when it was updated and how many
  hosts it gave or, in red, why it failed (tool not installed, session
  expired…); hovering over it shows the command that failed and what it
  answered, truncated. If it fails, what was there stays.
- **Read-only**: its hosts cannot be edited, moved or deleted, and whatever
  is put inside by hand is moved out to the folder above. They can be
  connected to, opened over SFTP, marked as favorites and **duplicated**
  (the copy goes next to the folder and is yours), and their notes can be
  read (**📃 View notes**). The folder itself is yours: **✏ Edit folder…**
  (or **Values for its hosts…**) gives it user, authentication, jump hosts,
  color…, and it can be moved and deleted. **🔌 Connect to all (n)…**,
  **▶ Run a command on its hosts…** and **📊 Status dashboard** work as in
  any folder.
- **Stable identity**: the identifier comes from the source (instance id,
  name in the inventory), so saved passwords, favorites and recent entries
  survive every update. If a host disappears from the source, its open tabs
  keep working (you are told), but they are not reopened on startup.
- **Sync, shared folders and backup**: the definition is synced, not the
  hosts: each of your computers fills it by asking its source, with the same
  identifiers. An inventory folder is not published (trying to do so tells
  you why), and if it is inside a folder that is published, it is left out
  and you are told. The backup carries the definition, because it is in
  `sessions.json`.

### Tunnels, jump hosts and X11

In a session's editor:

- **Jump hosts (SSH bastions)**: add, in order, the SSH sessions in the tree
  that have to be gone through (the list has a search box). It connects to
  the first, from it to the second, and so on to the destination; the editor
  shows the resulting path. If a jump host in turn needs others, they are
  inserted automatically. Available for SSH, SFTP, Telnet, VNC and built-in
  RDP (not with the external RDP client).
- **X11**: check "Forward graphical applications (X11)" so that the
  graphical applications you launch on that host are shown here, in the
  built-in X server or in the system's (see "Built-in X server").
- **Tunnels**: type, listen address and port, and destination. The terminal
  header shows how many are active. These tunnels live as long as the
  session's terminal, or any console opened over its same connection
  (**🗗 Another console here**), does.
- **Forward the SSH agent**: like `ssh -A`. The keys in your agent (OpenSSH
  on Linux, macOS and Windows; on Windows, also Pageant; or a password
  manager's, see "More ways to authenticate over SSH") become available on
  that host so you can jump from it to others with `ssh` or `git`, without
  copying any key.

### More ways to authenticate over SSH

Besides the password and the private key:

- **OpenSSH certificates**: with "Private key", if there is a
  `<key>-cert.pub` next to the key (what `ssh-keygen -s` leaves), the
  certificate is presented to the server, as OpenSSH does. The "certificate"
  field in the editor lets you point to another file and summarizes the one
  that will be used (identity, users it is valid for and validity). If the
  server does not accept it, or it has expired, the key alone is tried, and
  the notice or the error says what happened: expired, belonging to another
  key, the user is not among its principals, or an authority the server does
  not trust. **🔑 Keys** shows, for each certificate, the identity, the
  principals, the validity and the authority that signed it, and marks the
  expired ones in red. Importing or deleting a key takes its certificate
  along. Certificates loaded in the agent are offered too.
- **Second factor (TOTP)**: in the host's editor, "Second factor" accepts
  the TOTP secret in base32 or the `otpauth://…` address from the QR code
  (SHA-1/256/512, 6 to 8 digits, any period). It is stored encrypted in the
  vault, never in the clear. With the vault open, the editor shows the
  current code, how long it has left and a button to copy it. With "Fill in
  the code automatically when connecting" (checked when you type a secret),
  when the server asks for a verification code through keyboard-interactive,
  GodRemote answers it. With the vault locked, or if the server does not
  accept the code, you are asked as usual. It works both when the server
  asks for password and code together (PAM) and in two steps (with
  `AuthenticationMethods` set to `publickey,keyboard-interactive` or
  `password,keyboard-interactive`). The same code is never sent twice: if
  you have just opened another connection to the same host, it waits for the
  next one.
- **SSH agent and Pageant**: "SSH agent" uses the OpenSSH agent and, on
  Windows, also Pageant (PuTTY). **⚙ Settings → Connections → SSH agent**
  (only shown on Windows) chooses between automatic (OpenSSH and, if it is
  not there or has no keys, Pageant), OpenSSH only or Pageant only. Agent
  forwarding (`ssh -A`) uses the same one. **🔑 Keys** lists what is loaded
  in the agent. The Pageant part compiles for Windows, but has not been run
  (see "Known limitations").
- **A password manager's SSH agent**: **⚙ Settings → Connections → SSH agent
  path** is the socket (on Windows, the pipe) used instead of
  `SSH_AUTH_SOCK` or the OpenSSH pipe. It applies to "SSH agent" and to
  "Forward the SSH agent".
  - **Choose…** offers **The usual one (empty)** and the known paths on this
    system: on Linux, Bitwarden (`~/.bitwarden-ssh-agent.sock`, plus the
    Flatpak and Snap ones) and 1Password (`~/.1password/agent.sock`); on
    macOS, Bitwarden (also the App Store one) and 1Password
    (`~/Library/Group Containers/2BUA8C4S2C.com.1password/t/agent.sock`). On
    Windows both take over the OpenSSH pipe (the `ssh-agent` service has to
    be stopped first), so the path can stay empty.
  - KeePassXC loads its keys into the system agent: with it nothing needs to
    change.
  - `~` is the home folder. On Linux and macOS you are warned if there is
    nothing at the path. It belongs to each machine: it is not synced.
- **FIDO2 security keys** (`ed25519-sk`, `ecdsa-sk`): they are used through
  the SSH agent; `ssh-add` loads them and the agent asks the security key
  for the signature. With "SSH agent" there is nothing else to do. You can
  also choose the security key's file as "Private key": GodRemote looks for
  that key in the agent. Before signing, it warns you that you have to touch
  the security key. **🔑 Keys** marks them as "security key".

### When a server's key changes

The first time you connect to a server its key is saved, and every
connection checks that it is still the same. If one day it shows another
one, the connection **stops before sending anything** and GodRemote asks
you, showing:

- the host (and, if it is a jump host, that it is one);
- the **saved** fingerprint and the **received** one, one below the other;
- what may be happening: the host was reinstalled or changed its key, or
  someone is impersonating it.

**Cancel** leaves everything as it was, and so do Enter and Escape.
**Replace and connect** saves the new key and connects; it does nothing
during the first second, so that a stray double click cannot press it. There
is no "always accept". Before replacing it, confirm the received fingerprint
with whoever manages the server; if you did not expect the change, cancel.

- **It only asks about what you have just opened.** An automatic
  reconnection, the status dashboard, scheduled copies, watched files,
  tunnels and tabs opened at startup, inventories and running a command on
  several hosts do not ask: they fail, say why and do not retry. Connect to
  that host by hand and decide there.
- **In `known_hosts` only what belongs to that server changes.** It is the
  file the system's `ssh` also uses: the rest stays the same, and a copy is
  saved next to it first, `known_hosts.old`. For that server, **every key
  there was** stops being valid, the ones of other types too, as with
  `ssh-keygen -R`: anyone who kept an old one could go on impersonating it.
  If the line had several names (`web1,10.0.0.5 …`), the change is only for
  the name you connected with; the others keep theirs, because nothing was
  checked about them.
- If the file cannot be written, it says so and does not connect. A key
  marked as `@revoked` cannot be accepted.
- With **built-in RDP** and **FTPS** (full edition) the question is the
  same, with the certificate's fingerprint.
- With **presentation mode** the name and the address are hidden; the
  fingerprints are not, since you have to compare them.

### Outbound proxy

If the network does not allow going out directly, **⚙ Settings → Connections → Outbound
proxy** makes the first connection to each host go through an **HTTP**
(`CONNECT`) or **SOCKS5** proxy, with a user and password if it asks for
them (the password is stored in the vault). It works for SSH, SFTP, Telnet,
VNC and built-in RDP, for the first jump host in a chain and for the tunnel
manager's tunnels.

- Addresses of this very computer (`localhost`, `127.0.0.1`) never go
  through the proxy.
- **No proxy for** accepts comma-separated exceptions: a name, a domain
  suffix (`.internal`) or an address prefix (`10.`).
- Each host can ask for a direct connection in its settings (Advanced).
- The host's name is resolved by the proxy, not by this computer.

### Network profiles

A **network profile** keeps as one block whatever changes depending on where
you are: the **outbound proxy**, the **default jump hosts** and the **SSH
agent**. They are created under **⚙ Settings → Connections → Network profiles
→ 🌐 Network profiles…** and you switch between them in one click, there or in
the `🌐` chip on the **status bar** (which only shows up once there is a
profile).

- What a host has in its **form** wins over the profile, and what it inherits
  from its **folder** too: the profile only fills in what nobody states. The
  form says where its jump hosts come from, and the settings warn when the
  proxy is the profile's.
- When you switch profiles, **open connections are left alone**: it applies to
  the next ones, and it says so.
- Each profile's **proxy password** goes to the vault, never to the settings
  file.
- A profile can carry a **saved view** into the tree's search box, to see only
  the hosts that are needed in that place.
- **Picking the profile by itself** (off by default): GodRemote looks at
  *this* machine's configuration — DNS suffixes, the wireless network's name
  and whether the names each profile states resolve — and activates the one
  that fits. **It does not scan the network.** What you pick by hand wins
  until you ask for **🔄 Recognize the network**.
- Profiles are **synchronized**; which one is active and whether it is
  detected by itself belong to each computer, because they say where that
  machine is.

### Built-in X server

GodRemote comes with its own X server, written in Rust: there is nothing
else to install or start. In **⚙ Settings → Remote desktop and X11 → Graphical applications (X11)**
you choose between the **built-in X server** (the default on Windows) and
the **system's** (the default on Linux and macOS: the desktop, VcXsrv,
Xming, XQuartz…).

With the built-in one:

- Connect to an SSH host that has X11 forwarding checked and launch a
  graphical application from its terminal (`xterm &`, `xclock &`…). The
  server starts with the first application and the **X server** tab opens,
  with all the windows inside.
- Each window has its title bar: it is moved by dragging it, resized from
  any edge or corner, **maximized** with its button or by double-clicking
  the bar (and restored the same way), brought to the front with a click and
  closed with its cross. Dialogs appear centered over their window. The
  keyboard goes to the window that has the focus; the mouse, to the one
  under it.
- The **minimize** button on the bar leaves the window as a tile in a strip
  at the bottom of the X screen, and it comes back with a click.
  Applications that minimize or restore themselves are honored too.
  Maximized windows leave room for the strip.
- The **pointer** is the one the application asks for, and over the X
  screen there is only one: both the known shapes (text, hand, wait,
  resize…) and the image and animated pointers are handed to the system to
  be its pointer. With **each application in its own window**, image
  pointers are drawn on top with the system's hidden. Over the window edges
  the resize pointer appears.
- The screen adjusts itself to the size of the tab, and maximized windows
  follow it.
- The clipboard goes both ways: what you select in an application reaches
  the local clipboard, and the local clipboard is handed to the applications
  when you enter the tab. Inside, you paste as in X: with the middle button
  or, in `xterm`, with `Shift+Insert`.
- Closing the tab **stops the server** and closes the applications it had;
  it starts again by itself with the next one.
- **Also accept programs from this computer** makes it listen on
  `127.0.0.1`; the tab shows the `DISPLAY` to use (for example, from WSL or
  from a local terminal).
- **Each application in its own window** (experimental): in **⚙ Settings →
  Remote desktop and X11 → Graphical applications (X11) → Applications** you choose "in a tab" (the
  default) or "each in its own window". With the latter, each window of the
  remote applications appears as one more system window, with its title and
  its frame: it is moved, resized and closed like any other, and menus and
  drop-down lists appear in their place. The **X server** tab stays there as
  the control: closing it stops the server and closes the applications. The
  change applies the next time the server starts. It has only been tested on
  Linux with X11; on Wayland it is not available and the applications stay
  in the tab.

The server understands the basic X11 protocol (*core*: windows, drawing,
fonts, colors, keyboard, mouse and selections) and the extensions that
current applications ask for: **RENDER** (compositing with transparency and
anti-aliased text: used by GTK, Xft and Java), **SHAPE** (shaped windows),
**RANDR** (so that they know the size of the screen and when it changes),
**XKEYBOARD** (XKB: the keyboard map and state) and **XInput 2.0** (keyboard
and mouse as devices). With the last two, **GTK 4** applications start.

GTK 4 applications are best launched with `GSK_RENDERER=cairo` (for example,
`GSK_RENDERER=cairo gtk4-demo &`): without it they paint with software
OpenGL, send the whole window on every frame and, when maximizing or
resizing, may leave areas unpainted.

| Applications | Status |
|--------------|--------|
| Classic (`xterm` (also with `-fa`), `xclock`, `xcalc`, `xeyes`, `xlogo`, `xmessage`, `xfontsel`, `xev`) and utilities (`xdpyinfo`, `xprop`, `xwininfo`, `xlsfonts`, `xrandr`, `wmctrl`) | Tested |
| `xdotool` | Finds and inspects windows; cannot type or click (XTEST is missing) |
| **GTK 3** | Tested: keyboard (with Ñ and €), mouse, menus, clipboard both ways |
| **GTK 4** | Tested (`zenity` and `gtk4-widget-factory`; `gtk4-demo`, only by eye): keyboard (with Ñ and €), mouse, pop-up menus and wheel; better with `GSK_RENDERER=cairo` |
| **Qt 5** | Tested: keyboard, mouse, clipboard, and minimizing itself and coming back |
| **Tk**, **Motif** | Tested: buttons, menus, dialogs and typing |
| **Java (Swing)** | Tested: buttons and typing; the text is not anti-aliased |
| Qt 6, browsers (Chromium, Electron, Firefox), LibreOffice | Untested |
| Anything that needs OpenGL (GLX) | Does not work |

For whatever does not work here, the system X server is still available.

Remote applications are not to be trusted, and the server is built with that
in mind: a malformed request cannot bring GodRemote down (at most, the
application that sends it is kicked out) and the memory it can make the
server allocate is bounded.

### Built-in RDP: size, keyboard, files and sound

- **Pointer**: over the remote desktop there is a single pointer, the one
  the server asks for. It is not drawn inside the image: it is handed to
  the system to be its pointer, with the same shape and the same hotspot,
  so it is the computer's pointer that changes its look. On leaving the
  image, on changing tab, when the window loses the focus and when the
  session closes, the usual one comes back.

- **Live resizing**: in the RDP settings, with "Use the size of the tab",
  the option **Resize the desktop to fit the tab** (on by default) makes
  GodRemote ask the server for a desktop of that size, without reconnecting
  (the "Display Control" channel), whenever the size of the window or the
  tab changes. It waits until the size stops changing (0.35 s) and adjusts
  it to what the protocol allows: from 200 to 8192 pixels per side, width a
  multiple of 4, always rounding down. If the server does not support it,
  or grants a different size, the image is scaled as before.
- **Keyboard**: the built-in client announces this computer's keyboard
  layout to the remote host and types the text with it.
  - Where it gets it from: on Windows, the window's; on Linux, that of
    GNOME, KDE, XKB, `localectl` or the system configuration; on macOS, the
    input source; if unknown, the one for the language.
  - ñ, ç, what goes with AltGr (`@ # € [ ] { } \ |`) and the symbols arrive
    as on this computer. Accented vowels (typed with a dead key) and
    anything without its own key travel as Unicode characters.
  - Shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Alt+letter`) use that letter's
    key in the layout.
  - In **⚙ Settings → Remote desktop and X11 → Remote desktop (RDP) and SSH library → Keyboard
    layout for RDP** you choose another one for all hosts; by default it is
    **This computer's**. It is per machine: it is not synced.
  - In the settings of each RDP host, row **Keyboard**, you choose one for
    that host: **Same as Settings** (the default), **This computer's** or one
    from the list.
  - These have their own table: Spanish (Spain and Latin America), English
    (US and UK), French, German, Italian and Portuguese (Portugal and
    Brazil). Any other is announced all the same and its text goes entirely
    as Unicode.
  - The tab header shows the announced layout (**⌨ ES**).
  - If something other than what you type comes out on the remote host, its
    session uses another layout: choose it in the host's settings.
- **Files through the clipboard** (with "Share clipboard", if the server
  supports it):
  - *From the remote host to this computer*: when you copy files or folders
    on the remote host, the tab header offers **⬇ Save the N files copied
    on the remote host…**. You choose the destination folder; if any of
    them already exists, you are asked: **Replace**, **Skip** or **Cancel**.
    Progress is shown in the header, with **⏹ Cancel**, and anything left
    half-done is deleted.
  - *From this computer to the remote host*: the **⬆ Copy files to the
    remote clipboard…** button, or dropping files and folders on the tab.
    Then paste them on the remote host with Ctrl+V (for example, in Windows
    File Explorer), even if there is no text in this computer's clipboard. A
    Ctrl+V pressed right after dropping them waits until the remote host has
    them. A text copied here after offering them replaces them in the remote
    clipboard. Two files with the same name are renamed ("name (2).ext").
  - If the full texts do not fit in the header, the buttons become **⬇ Save
    N files…** and **⬆ Copy files…**, with the full text in the tooltip. The
    header never wraps onto two lines, because that would change the size of
    the tab and, with it, that of the remote desktop. If it still doesn't
    fit, the desktop size is no longer shown and the host name is cut short.
- **Sound**: **Play the sound of the remote host**, in the RDP settings (off
  by default), plays it through the audio output of this computer. If there
  is no output, you are told once in the header ("🔇 No sound: …") and the
  session continues without sound. On Windows Server, the "Windows Audio"
  service has to be running.
- **For debugging**: `GODREMOTE_RDP_TRACE=1` logs the protocol steps,
  without credentials, and the announced keyboard layout. Of the files being
  uploaded it logs, without names or contents: each offer (how many files
  and how big), the remote host's locks and, for each file it asks for, the
  size, the first and last chunk and the errors with their reason.
  `GODREMOTE_RDP_SONIDO_WAV=file.wav` saves the sound to that file instead
  of playing it.

### Tunnel manager

**🔀 Tunnels**, in the top bar, stores tunnels that do not depend on any
terminal. Each one has a name, the SSH host in the tree it goes through
(with its jump hosts and its authentication, inherited or its own), the type
(`-L`, `-R` or `-D`), where it listens and where it leads.

- **▶ Start** opens an SSH connection just for that tunnel; **⏹ Stop**
  closes it. The button in the bar shows how many are running, in green, or
  in red if any has failed.
- **Start it when GodRemote opens** starts it automatically (after the vault
  is unlocked, so as not to ask for passwords that are already saved).
- If the connection drops, the tunnel comes back up by itself with the same
  waits and the same limit of attempts as the terminals (**⚙ Settings →
  Connections**).
- The tunnels are stored in `tunnels.json` and are included in the backup.

**The tunnel at hand, in the status bar.** On the left of the bottom bar
(the one that says on the right how the vault is) there is always one of
the manager's tunnels, with its name and its state —**Stopped**,
**Starting…**, **Running**, **Failed** or **Reconnecting…**— in the same
colors as the manager.

- **Clicking it** starts it if it is stopped and stops it if it is running.
- With the **right button**: **▶ Start** / **⏹ Stop**, **⭐ Pin to the bar**
  (or **Remove from the bar**) and **🔀 Tunnel manager…**.
- Which tunnel: the **favorite**, if there is one; if not, the one running;
  if there are several, **🔀 N tunnels running**, which opens the manager;
  if none is running, a discreet **🔀 Tunnels**; and with no saved tunnels,
  nothing.
- The **favorite** is set with the **⭐ Favorite** checkbox in the tunnel's
  settings, and a **⭐** appears next to its name in the list. Only one can
  be it. It is stored in `tunnels.json` (`favorito`), and files from earlier
  versions load the same, with no favorite.
- With a narrow window, the tunnel's name is cut before it pushes anything
  on the right.

**Notices take turns.** That same corner is where the application's notices
appear. Each notice takes the tunnel's place for a few seconds and then the
tunnel comes back: 6 seconds for normal ones and 15 for errors, or 3 each
while others are waiting their turn, so that a burst does not keep the bar
busy for a minute. None is lost and none gets stuck.

### Activity panel

GodRemote does things on its own in many places at once, and each one had
its own window. **⏱ Activity** gathers them all into a single list: what is
running, what has just finished and what has failed, with a way to stop it
and to go where it is.

It opens from **🛠 Tools → ⏱ Activity…** (which also says how many things
are running), from the command palette, with **Ctrl+Shift+A**, or by
clicking the counter in the status bar.

**What it counts.** Everything it already did, with nothing about it
changed:

- **Browser transfers** (SFTP and FTP), including server-to-server ones and
  folder synchronizations, with their progress. Ones launched together —a
  selection, a hundred files from a synchronization— go in **a single row**
  with their count ("⬆ 12 files") and the sum of their progress, so a burst
  doesn't fill the list.
- **What you drop on a terminal tab** and is being uploaded.
- **Tunnels** from the manager (local, remote and dynamic): starting,
  running, reconnecting or failed.
- **Tunnelled browsers** that are open.
- **Followed files** (📜) and **looks at watched files** (👁), with the
  latest trouble for each.
- **Scheduled folder copies**: the pass that is running, with how much it
  has copied, and the last pass's failure until you have seen it.
- **The status dashboard** while it is watching, with how many hosts it
  watches and how many checks are failing.
- **Connect to all** the hosts in a folder: how many are done, which ones it
  is on and, at the end, which ones did not get in.
- The **command across a folder's hosts** (how many have finished and how
  many failed) and the terminal **broadcast**, while it is on.
- The **download of a new version** of GodRemote, with its progress.

**Each row** says what it is, which host it belongs to, since when and how
it is going, and offers:

- **⏹ Stop**, only when it really can be stopped: cancel a transfer, stop a
  tunnel, close a browser, stop following a file, cancel a copy pass, stop
  the status dashboard from watching, interrupt what is left of a command
  across several hosts, stop connecting to the ones that are left, stop
  downloading a new version, or turn the broadcast off. It goes through the
  same path as that thing's own window: a transfer cancelled halfway ends up
  exactly as it would cancelling it in the browser.
- **➡ Go** to where it is: its tab, its window or its settings.
- **🗙** to drop something that has already finished from the list.

**What stays and what doesn't.** Whatever finishes well goes away on its
own after a minute; whatever fails stays until you drop it (with 🗙 or with
**🗑 Clear what finished**), so a failure at 3 a.m. is still there in the
morning. The **Only what is running** checkbox leaves just what is in
flight. None of this is saved to disk: once GodRemote closes there is
nothing running left to count.

**In the status bar**, on the right, a counter: **⏱ 3 running** in green,
**⏱ 2 failed** in red, or both. Clicking it opens the panel. With nothing
to count, it takes no space.

**The list shows no secrets**: the host name, the file and the state, and
nothing else. The command being run across several hosts is not shown (it
could carry a password), nor is anything the terminal shows, and paths and
messages coming from the server are cleaned and trimmed before being
displayed. With presentation mode on, the panel is hidden like the rest of
the interface.

### Browser tunnelled through the server

**🌐 Browser** opens the browser you already have installed (Chromium,
Google Chrome, Microsoft Edge or Brave) with **all its traffic going out
through the SSH connection of the chosen host**. In that window, `localhost`
is the server's: type `localhost:8006` and its Proxmox comes up,
`localhost:9090` and its Cockpit does, or whatever internal name and port you
want. Nothing to configure, neither in the browser nor on the server.
GodRemote does not install or download any browser.

It is in:

- the right-click menu of an SSH host in the tree;
- the right-click menu of its terminal tab and of the terminal itself, next
  to **📂 Open SFTP**;
- a click on one of the server's own addresses (`http://localhost:3000`…) in
  its terminal, and **🌐 Open through this server** in the right-click menu
  of any other (if that host's browser is already open, it comes up in
  another tab);
- the command palette (`Ctrl+Shift+P`): "Browser for this terminal's host";
- **⚙ Settings → Keyboard and mouse**, as the **🌐 Host browser** action, to
  give it a shortcut (it has none by default) or to put it on the top bar
  from **⚙ Settings → Menu**.

When you use it, GodRemote reuses that host's terminal SSH connection if it
is still alive (and if not, connects as usual, with its vault, its jump
hosts and its proxy), brings up a **SOCKS5 proxy on 127.0.0.1 and a free
port** over that connection and launches the browser against it. Names are
resolved by the server, not by your computer.

While it is open you can see it and close it from that host's terminal
header, where the button becomes **🌐 Browser ⏹** in green (hovering it
shows the port), and from **🔀 Tunnels → 🌐 Open browsers**, with the host,
its port and a **⏹**. It closes by itself when its window is closed, when
the tab it came from is closed (unless another terminal of that host is
still connected), when the connection is lost and when you quit GodRemote;
its tunnel goes with it. The browser profile of a **temporary connection**
is deleted when the last tab of that connection is closed, and also when you
quit GodRemote. If you opened it from the containers window with its tabs
already closed, it is deleted when the browser closes; and if GodRemote ended
badly, the next time GodRemote starts. You can have several hosts at once,
each with its own window and port.

**Start page per host**: in the host's settings, **Tunnelled browser →
Browser: start page**. Empty (the default), the window opens blank and you
type the address yourself. Only `http://` and `https://` are accepted.

**⚙ Settings → Connections → Tunnelled browser** (per computer: not synced):

- **Browser**: the path, or the name if it is in the PATH; empty, the first
  one found. **📂** to choose it and **Check** to see which one will be used
  and its version.
- **Clean window, without an address bar**: off by default; it only applies
  to hosts that have a start page set, and the window opened by clicking a
  link always has its address bar.
- **🗑 Delete the saved profiles**, with how many hosts have one. Each host's
  settings have **🗑 Delete the browser profile**.
- **View and choose the profiles** opens the list, one row per profile: the
  **host's name**, what it takes on disk, when it was used and its own
  **🗑**. Profiles of hosts no longer in the tree are marked as
  **orphan**, which are the ones worth cleaning up. The profile of an open
  browser cannot be deleted: it says so instead of failing.

If no browser is found it says what to install, with a **Download Chromium**
button, and no tunnel is left open.

GodRemote **does not intercept or modify requests**, and does not look at
which ports the server has open: it only opens the already-configured
browser.

### Server info bar

Under each SSH terminal there is a bar with the server's status. The gear on
the bar itself (or **⚙ Settings → Server info bar → Choose what it shows…**) opens its settings:

- **What is shown, and in what order**: session name, server name, user and
  address, IP addresses, operating system, kernel, uptime, load average, CPU
  usage, memory, swap, free disk space, network traffic, logged-in users,
  processes and server time.
- **Disks**: the paths whose free space you care about (`/, /home, /var`).
- **Update every** so many seconds, small usage bars, and from what
  percentage a value is painted in the warning or error color.

**Settings per host.** What you change from the **⚙** on a host's bar
applies to that host only. Hosts without their own use their folder's, and
if there is none either, the general settings from **⚙ Settings**. That
window warns that it holds the general settings and counts how many hosts
and folders have their own.

- At the bottom of the window opened by the bar's **⚙**:
  - **Save for this host only** (the usual).
  - **Save for the folder “X”**: for the hosts in the folder and its
    subfolders that do not have their own.
  - **Apply to all hosts**: writes it into the general settings, and this
    host drops its own.
  - **Back to the general settings** (or **Back to the settings of the
    folder “X”**) and **Cancel**.
- Right-click on the **⚙**: **Configure this host's bar…**, **Back to the
  general settings** and **General settings…**.
- When a bar does not use the general settings, its **⚙** is shown in the
  link color with a dot. Its tooltip says whether they are its own or which
  folder they come from.
- In the host's settings, the **Server info bar** section chooses between
  **Use the general settings** (or **Use the settings of the folder “X”**)
  and **This host's own**. In the folder's settings, the **Server info bar
  settings for these hosts** checkbox.
- Changes reach the open bars at once: the query is restarted without
  reconnecting the terminal.

**Warnings at a glance.** Whatever goes over the warning (orange) or error
(red) color shows up **at the end of the bar, on the right**, for example
"⚠ /home:95% /:80% +3".

- **At most the two most urgent** are shown and the rest are counted in
  **"+N"** (so is whatever does not fit by width). Red comes first, then
  from highest to lowest. The triangle has a tooltip listing them all; the
  "+N", one for those not shown.
- Clicking a warning opens its detail panel (disks, CPU, memory…).
- It covers the CPU (if it has been above for about 15 seconds), memory,
  swap, load and the disks in the list, as long as the bar shows them.
- With **Also for the other mounted disks**, it also warns about disks that
  are not in the list. All of them are checked roughly once a minute,
  leaving out what is not a disk (tmpfs, overlay, squashfs, read-only…).
- Both options are on the **Warnings at a glance** row of the bar's window;
  the checkbox is called **Summarize them at the end of the bar**.
- The summary does not shrink while it warns about the same things, so the
  bar does not jump in width with every sample. Long mount points are cut
  at the front ("…/lib/mysql:95%").

The data is requested over a separate channel of the same SSH connection:
nothing is typed in your terminal and no other connection is opened. The
server needs a POSIX shell (`sh`); CPU, memory and network usage come from
`/proc`, so on systems other than Linux only the name, the system and the
disk appear. On hosts where it does not apply (routers, switches) it is
turned off in the session's settings, under "Terminal: tab color, bar and
background".

**Detail of each value.** With the connection established, click any value
on the bar and a panel opens above it, pointing at it with an arrow. It is
updated with each sample and closes when you click outside, with Escape,
when you click the same value again or when you switch tabs.

- **Disk**: a table with all the mounted file systems.
  - Columns: mount point, usage (%) with the bar's warning and error colors,
    used, free, total, device and type ("(ro)" if it is read-only).
  - Clicking a column title sorts by it; again, in reverse.
  - The **🔍 Filter…** box keeps only those with that text in the mount
    point, the device or the type.
  - **Disks only** (checked by default) hides tmpfs, overlay, squashfs,
    read-only ones and other file systems that do not fill up with use.
  - The disks the bar watches carry a color mark and are always shown. If
    there are several on the bar, clicking another one makes the panel
    point at it.
- **Processes**: the 15 using the most CPU (**Most CPU**) or the 15 using
  the most memory (**Most memory**), with PID, user, % CPU, % memory,
  memory and command; below, the total number of processes.
- **CPU** and **Load**: total usage, processor, cores and load average over
  1, 5 and 15 minutes (also per core); graphs of the last 10 minutes (usage
  and 1-minute load) and the usage of each core.
- **Memory** and **Swap**: a bar with what is in use, the cache that can be
  freed and what is free; available, buffers and cache, total and swap; and
  a graph of the last 10 minutes.
- **Network**: download, upload, received and sent for each interface, and
  a traffic graph. With **All interfaces**, the loopback and the virtual
  ones are shown too; they do not count toward the total.
- **Users**: who is logged in according to `who` (user, terminal, since when
  and from where).
- **Name, destination, IP, system, kernel, uptime and time**: the host's
  full sheet: session, connection, name, operating system, kernel and
  architecture, kernel version, processor and cores, memory, uptime and when
  it booted (in this computer's time), server time and the IP addresses of
  each interface.

**📋 Copy** copies the detail as tab-separated text; the values in the
system sheet can also be selected.

The graphs use the samples the bar already takes. What the bar does not ask
for (all the disks, processes, users, per-core usage, addresses, processor
model) is requested over another channel of the same connection, and only
while its panel is open:

- the commands have bounded output (`ps … | sort | head`, `who | head`,
  `df -Pk`, `ip -o addr` or `ifconfig`) and do not use `sudo`;
- on the server they carry the mark `detalle=<panel>`, so they can be
  recognized in `ps`;
- when the panel closes they stop running.

### Status dashboard for a folder

Right-click a folder (or a saved view) → **📊 Status dashboard** (or, in the
palette, "Status
dashboard for the hosts in a folder", which takes the selected folder). A
window opens that watches all the SSH hosts in the folder and its subfolders
at once:

- **What it shows for each host**: connection status, latency, CPU usage,
  load, memory, the fullest disk, uptime, a sparkline of the last few
  minutes (CPU or load) and the time of the latest data. Hovering over a row
  shows the details: load over 1, 5 and 15 minutes, memory, all the disks
  and the error if there is one. What a host does not provide (another Unix,
  a cut-down BusyBox) is left empty.
- **Refresh**: every 10 seconds by default. Each host keeps its connection
  between refreshes; a lightweight query runs over it (it reads `/proc` and
  calls `df`) and latency is measured with an SSH probe. Closing the window
  closes all the connections. When collapsed (the triangle in the title) it
  keeps watching and notifying, but does not repaint.
- **Table**: clicking a column header sorts by it, and clicking again
  reverses the order. The box searches like the tree (name, address, user,
  folder, notes or `#tag`) and also by status, by a failing check or by an
  alert typed in full. "Only with problems" leaves only what is going wrong.
  A double-click opens the host's terminal; right-click → "Retry now".
- **Connections**: at most 32 open at once (adjustable), and they are opened
  four at a time. If the folder has more hosts than the limit, they take
  turns: each one connects, gives its data and makes way.
- **If a host goes down** it is retried automatically, with waits of 2, 5,
  10, 20, 30, 60 and 120 seconds. There is no further retry if what fails is
  the authentication or the server's key; if the key has changed, the
  dashboard says so and you have to connect to that host by hand to review
  it.
- **Credentials**: passwords or passphrases that are not in the vault, and
  the keys of unknown servers, are asked for as in the rest of the
  application when the dashboard is opened or when you press "Retry now". If
  you cancel, the host stays at "credential missing" and the others carry
  on. Automatic reconnections never ask. When the vault locks, the dashboard
  forgets the credentials; when it is unlocked, the hosts that were waiting
  for one are retried automatically.
- **Alerts** ("⚙ Refresh and alerts" button):
  - CPU above 90%, or load above 2 per core, for 3 samples in a row;
  - memory above 90%;
  - fullest disk above 90%;
  - host unreachable (the attempt to connect fails) or without access (a
    credential is missing, or the server rejects it).

  The row is highlighted and the value is shown in red. The application
  notifies you in its status bar, at the bottom of the window, when an alert
  is raised and when it is resolved, not on every sample; those that
  coincide go in a single notice. When one is raised, the desktop tells you
  too (see "Desktop notifications"). The history of the last 200 is kept at
  the bottom. Each threshold can be changed or turned off; they are stored
  in `settings.json` (`panel_estado`).

### Scheduled checks in the status dashboard

The dashboard's **☑ Checks** button opens the **Scheduled checks** window:
your own commands that the dashboard runs periodically on the hosts in a
folder and its subfolders, or on all of them.

- **What each one has**: name, folder, command, **Every** (minimum 30 s;
  5 min by default), **Time limit**, **Passes if** and **Notify after** N
  **failures in a row** (2 by default).
- **When it passes**: the exit code is 0; the output contains or does not
  contain a text (literal, case-sensitive); or the first standalone number in
  the output is less than or greater than a value.
- **Creating and saving**: **➕ New** or **Examples** (active systemd
  service, local port listening, space used in a directory). Nothing runs
  until you press **Save**; there are also **Discard** and **🗑 Delete**.
- **How they run**: over the connection the dashboard already has with each
  host, one at a time, respecting the connection limit. The output is
  truncated and shown as text.
- **In the table**, each check is a column with ✔, ✖ (amber for a one-off
  failure, red once it has notified) or ? (unknown; for example, host down).
  Hovering shows the status, since when, the last run and its output.
  Right-click a row → **☑ Run its checks again now**.
- **Summary and notices**: the summary counts "N checks failing". When it
  goes from OK to failing (after N failures in a row) and when it recovers,
  it goes into the alert history and notifies you like the threshold
  alerts, without repeating while it is still failing. After a failure it
  is run again sooner (within a minute at most) to confirm it.
- **Background**: **Keep watching with the window closed** (in this window
  and in **⚙ Refresh and alerts**) keeps the dashboard working when its
  window is closed. An indicator stays in the status bar ("📊 2 checks
  failing", "📊 Watching N host(s)"): a click reopens the dashboard and the
  right button offers **📊 Open the dashboard** and **⏹ Stop watching**.
  **With GodRemote closed, nothing is watched.**
- **Where they are stored**: in `settings.json`
  (`panel_estado.comprobaciones` and `segundo_plano`). They are synced
  between your computers along with that setting; if changes arrive with a
  dashboard open, you are told and they are applied on reload (🔄). They are
  never published or accepted through shared folders.

### Themes

By default GodRemote **follows the operating system**: it uses the
"GodRemote Claro" theme if the system is in light mode and "GodRemote
Oscuro" if it is in dark mode, and switches by itself when the system
changes (within a few seconds; up to about twenty if the window is idle).
**🎨 Themes** opens the manager:

- **Follow the system (light or dark)** turns that mode on or off. With it
  on, you choose which theme goes with each mode (any in the list, including
  your own) and you can see which one the system is in.
- Choose a theme from the list and it is applied instantly. When following
  the system, it becomes the theme for the mode the system is in at that
  moment; when not following it, it is the fixed theme.
- **Duplicate and edit** opens the editor, with everything grouped into
  sections. Changes are shown live:
  - **Colors** of the interface and the terminal, including the 16 ANSI
    ones.
  - **Font and line spacing**: font size of the interface, headings, small
    text, buttons, terminal and info bar; line spacing of the interface and
    the terminal, and spacing between the letters of the terminal.
  - **Spacing and shape**: horizontal and vertical spacing between items,
    button padding, minimum height of rows and buttons, rounding, border
    thickness, window and menu margins, tree indentation, scrollbar width
    and terminal margin.
  - **Terminal background** (see below).
- **Download base theme** saves a readable JSON to modify with any text
  editor; **Import a theme** loads it (you can also drop the file on the
  window).

The system mode is read from the registry on Windows ("app mode" under
*Personalization → Colors*), from the preferences on macOS and, on Linux,
from the desktop portal (`org.freedesktop.appearance`) or, failing that,
from the GNOME/GTK or KDE settings. If it cannot be found out (a window
manager without a desktop, for example), the fixed theme is used. Anyone who
had already chosen a theme in an earlier version keeps it: the automatic
mode only turns itself on if they were still using the default one.

**"GodRemote Claro"** (the light theme) is made to be easy to read, with
its contrast measured according to WCAG:

- no pure white on large surfaces; windows, menus and bars are a shade
  lighter than the panels;
- buttons, fields and checkboxes have a border (also in your own light
  themes, worked out from their colors);
- the selection is light blue with the text in dark blue, and the same blue
  marks the field that has the focus;
- the terminal colors are designed for a light background: the 16 ANSI
  colors reach at least 4.5:1 against it, and the interface's weak text,
  5.4:1.

A theme is a JSON like this one; any missing fields are taken from the base
theme (the file that "Download base theme" gives you has them all):

```json
{
  "nombre": "Mi tema",
  "oscuro": true,
  "interfaz": { "fondo": "#1b1b1b", "acento": "#d35400", "texto": "#c4c4c4" },
  "terminal": { "fondo": "#1a120b", "texto": "#ffd9a8", "ansi": { "rojo": "#cc6666" } },
  "letra": { "interfaz": 14, "terminal": 16, "interlineado_terminal": 1.2 },
  "forma": { "redondeo": 4, "espaciado": 8, "relleno_botones_vertical": 4 },
  "fondo_terminal": { "tipo": "texto", "texto": "PRODUCCIÓN", "color": "#ff5c5c",
                      "opacidad": 15, "giro": -25, "repetir": true }
}
```

### Terminal background

In the theme editor, **Terminal background** lets you put behind the text:

- a **text** (for example `PRODUCCIÓN`), with its size, color and rotation,
  once or repeated all over the terminal like a watermark;
- an **ASCII drawing**, typed, pasted or loaded from a text file;
- an **image** (PNG, JPEG, GIF, BMP or WebP), at its own size, fitted,
  filling, stretched or tiled.

In all three cases you choose the **opacity** (from 0 to 100%) and the
position. The image is stored inside the theme itself, so it travels with it
when exported; very large ones are scaled down when loaded.

Each host can also have **its own background**, which replaces the theme's:
in the session's settings, "Terminal: tab color, bar and background" →
"Custom background for this host". It is useful for telling sensitive
servers apart at a glance.

### Another console on the same host

**🗗 Another console here** (`Ctrl+Shift+N`) opens another tab on the same
host **over the connection you already have**: no password, no code and
without going through the jump hosts again. It is in the terminal's
right-click menu and in its tab's, in the command palette and, if you like,
on the top bar (**⚙ Settings → Menu**).

- It starts **in the same folder** if the shell announces it: in the window
  title (the `bash` of Debian, Ubuntu or Fedora does so out of the box) or
  with the OSC 7 sequence. Otherwise, in the home folder.
- It opens **next to** the first one and takes the keyboard. In a split view
  with only some terminals chosen, it joins them; if the first one is in its
  own window, it opens in the main one.
- **Closing one does not cut the others**, not even if you close the first.
  If the connection drops they all drop, and each one comes back on its own.
- **The host's tunnels are not opened twice**: they stay open while any
  console is left. Graphical applications (X11) and the forwarded SSH agent
  work in all of them.
- **Commands on connect** are not sent in the new one, as they could take it
  out of its folder; they are when that tab reconnects.
- From a tab with **tmux** it opens a plain shell in the folder of the
  visible pane, without asking for the session. From a **container** shell,
  another one in the same container. From a tab that is **root**, the new
  one logs in with the usual user.
- If the server does not allow more sessions on the same connection
  (`MaxSessions`), it connects again and the tab says so.

**Duplicate** still opens a separate connection.

### Split view

**⊞ Split**, to the left of the tabs, tiles the terminals: all the open ones
or only the ones you choose, with as many columns as you like. A click on a
terminal gives it the keyboard (it is marked with a frame); a double-click
on its title, or its enlarge button, makes it full screen. Its **×** closes
the tab, with the usual question if the session is connected. With split view
on, the **📡 Broadcast** button moves to the tab bar: it is the convenient
way to type on several servers while seeing what each one answers.
**🔌 Connect to all** can open the hosts in a folder already laid out like
this.

### Workspaces

**📑 Workspaces**, in the top bar, saves and opens named sets of tabs. For
example, "On call": four terminals to production, tiled, the status
dashboard of a folder and a tunnel from the tunnel manager.

- **💾 Save what is open as a workspace…** saves:
  - the tabs in their order, with the name they were given by hand, their
    tmux session and, in file browsers, their folders;
  - which one is active;
  - the split view: which terminals and how many columns;
  - if their checkboxes are ticked, the **running tunnel manager tunnels**
    and the **open status dashboard**.

  It is saved **as a new workspace** or **over an existing one**. The dialog
  shows what will be saved and what cannot be reopened, with the reason:
  containers, quick, temporary or link connections, remote file editor, file
  comparisons and X server.
- **Opening**: from the menu (**▶ On call**), from the palette ("Workspace:
  On call") or from the command line with `godremote --workspace "On call"`
  (also `--espacio`; by its name, case-insensitively, or by its identifier).
  If GodRemote is already open, that window opens it.
- With tabs open, you are asked **Add to what is open** or **Close what is
  open and open**:
  - closing goes through the usual questions (connected sessions, unsaved
    files); if it is cancelled, nothing is opened;
  - the workspace's tunnels that are not running are started;
  - opening a workspace does not count in "🕘 Recent".
- **Manage workspaces…** offers **▶ Open**, **⟳ Update with what is open
  now** (the save dialog, over that one), **✏ Rename**, **⬆** / **⬇** to
  reorder, **🗑 Delete** (it asks first and closes nothing) and **Open this
  workspace on startup**: while it is ticked, it replaces reopening the tabs
  from last time. Hovering over the name shows its tabs.
- **Whatever no longer exists** (hosts, folders or views of the dashboard,
  tunnels) is skipped when opening, and the status bar says so. The last
  notice stays in the management window, which also warns in advance about
  tabs whose host no longer exists.
- They are stored in `espacios.json`, are included in the backup and are
  synced between your computers, with their order. They are not published in
  shared folders.

### Search, log and reconnect

- **Search** (`Ctrl+Shift+F` or the 🔍 button): searches the screen and the
  whole scrollback, highlights the matches and jumps between them with Enter
  and Shift+Enter.
- **⏺ Log** saves to a text file whatever the terminal shows, without colors
  or escape sequences. In **⚙ Settings → Files and logs** you can ask for logging to be
  always on, with the time on each line, and choose the folder. To save the
  session with its timing and watch it again, see "Recording and replaying
  sessions".
- **Reconnection**: if a terminal or an SFTP browser loses its connection, it
  reconnects by itself, with increasingly long waits, keeping what was on
  screen (see "SFTP: when the connection drops"). There is no retry when what
  fails is the password or the key, when the server's key has changed (press
  **Reconnect** to compare the fingerprints), when one of its jump hosts is no
  longer in the tree, or when you close the session yourself. A server that
  accepts the connection and does not answer the SSH greeting within 30 s is
  given up on, instead of staying at "Connecting…". With GodRemote minimized,
  dropped connections and tunnels are retried all the same. It is adjusted (or
  turned off) in **⚙ Settings → Connections**; in **General** you can also ask
  for the tabs from last time to be reopened on startup.

### Keeping the connection alive (keepalive)

In **⚙ Settings → Connections → Connection**, the row **Keep the connection alive: every
[N] s; consider it lost after [M] unanswered**. By default, every 30 s and
lost after 4: about 150 s without receiving anything.

- SSH (also SFTP, jump hosts, tunnels and the status dashboard) uses the
  protocol's keepalive. Anything that arrives from the server resets the
  count. If it does not answer M in a row, the connection is considered lost
  after about N×(M+1) s and automatic reconnection opens it again.
- Telnet, VNC, built-in RDP and FTP use the system's TCP keepalive, with the
  same interval and M probes.
- **0 s**: none is sent. **0 unanswered**: they are sent, so that firewalls
  and routers do not forget the connection, but it is never considered
  lost. This is for servers that do not answer keepalives.
- Each host can have its own: in its settings, **Connection: keepalive → Own
  keepalive for this host**. A folder can give one to its hosts: **✏ Edit
  folder… → Values for the hosts in this folder → Keepalive for these
  hosts**.

**Sessions that close by themselves.** If a session ends with "The server's
shell closed the session after a while with nothing typed (the server's
TMOUT or autologout)…", it is the server that closes it (on hardened ones it
is often `TMOUT=900`, 15 minutes) and no keepalive prevents it; with tmux
you go back to the same session when reconnecting. Locking the vault does
not close sessions either (see "Credential vault").

### Old switches and routers

Many old switches, routers and servers only speak SSH algorithms that are no
longer considered secure. GodRemote does not use them by default: the
connection stops before anything is sent, and the message says what the
server offers and whether allowing them fixes it. At the top of the tab,
**Allow them for this host and reconnect** allows them and connects again;
they are saved in its settings once it has connected to it and they were
needed (if its key is rejected, the settings do not change). If the problem is
with a jump host, it says which one and allows them for it.

They can also be turned on by hand:

- in the host's settings, **Allow old SSH algorithms**;
- in a folder, **✏ Edit folder… → Values for the hosts in this folder →
  Allow old SSH algorithms with these hosts**. A host or a subfolder can say
  no to what the one above allows.

**What it means**: someone with resources who is on the network could
decrypt the connection or impersonate the host. Allow them only where there
is nothing else.

**What is added**, after the usual ones (anything that supports something
better keeps using it):

- key exchange: `diffie-hellman-group14-sha1`,
  `diffie-hellman-group-exchange-sha1` (2048 bits or more) and
  `diffie-hellman-group1-sha1`; and, ahead of them, `ecdh-sha2-nistp256`,
  `ecdh-sha2-nistp384` and `ecdh-sha2-nistp521`, which are not insecure but
  the SSH library does not offer by default;
- encryption: `aes256-cbc`, `aes192-cbc`, `aes128-cbc` and `3des-cbc`;
- integrity: `hmac-sha1` and `hmac-sha1-etm@openssh.com`.

The `ssh-rsa` host key and the SHA-1 signature of a user's RSA key, when the
server supports nothing better, always work, with nothing to turn on.

It covers everything that goes over SSH: terminals, SFTP, tunnels, jump
hosts, the status dashboard, commands on several hosts, following a file and
the connection diagnostics. Each host carries its own permission: a jump
host's is not valid for the destination, nor the other way round. It is read
when connecting: with a tab already open, reconnecting is enough.

While any of them is in use, the tab's header shows **🔓 Old SSH** (just the
padlock if there is little room); hovering over it tells what the connection
was made with, and to which host.

In a quick or temporary connection, for a host in a shared folder and for
those generated by an inventory, the button is **Allow them in this tab only
and reconnect**: there are no settings to change. It also holds for whatever
is opened from that tab. The permission is not published in shared folders nor
accepted from them, and it does not arrive when importing hosts; it is synced
between your computers.

The hardened SSH edition does not have them: it does not show the checkbox,
keeps whatever permission each host has and, if the connection fails because
of it, says so.

### tmux: back to the same session after a drop

When the network drops, the SSH session dies and so does whatever was
running in it. If the server has tmux, GodRemote can go back to the same
session, with everything it had running.

- In an SSH host's settings, under "Terminal: tab color, bar and
  background", the **tmux** row offers **No** (the default), **Ask when
  connecting** or **Always this session:** with its name (if it does not
  exist, it is created). A folder can give this value to its hosts
  (**✏ Edit folder…** → **tmux on its SSH hosts**); if the host inherits it,
  its settings say so: "As its folder '…': …".
- **When connecting**, before opening the shell, GodRemote asks the server
  which tmux sessions it has, over a separate channel of the same
  connection.
  - With **Ask** a picker appears inside the tab: each session with its
    name, its windows, whether it is **free** or **in use** and when it was
    created, and below them **➕ New session:** with a suggested name
    (**Create and enter**) and **No tmux: the normal shell**. It is driven
    with the arrow keys and Enter; Esc carries on without tmux.
  - With **Always** it goes straight in.
  - If the server does not have tmux, the normal shell opens and you are
    told once in the tab.
- **When reconnecting** (by itself or with **⟳ Reconnect**) and **when the
  tabs are reopened on startup**, it goes back to the same session without
  asking. If **No tmux** was chosen in that tab, it goes back to the normal
  shell.
- **In the header** of the terminal, **tmux: name** appears, with a menu:
  **Detach the session** closes the tab without asking and leaves the
  session alive on the server; **Switch session…** opens the same picker to
  move the tab to another session or to a new one, without reconnecting.
- **Commands on connect**: with tmux they are only sent when the session has
  just been created, never when going back to one that already existed
  (they would be typed into whatever was running). It is tmux itself that
  decides whether the session is new, so the result is correct even if two
  tabs arrive at the same time.
- **Duplicating** a tab with tmux asks which session to enter. The original
  tab's session shows as **in use** and can be chosen: tmux lets two
  terminals share it. Split view and broadcast work the same.
- **🗗 Another console here** does not ask: it opens a plain shell, without
  tmux, in the folder of the visible pane, and stays without tmux when
  reconnecting.

### Containers: Docker, Podman and Kubernetes

The containers window opens in three ways:

- Right-click on an SSH host → **🐳 Containers…** (opens its own
  connection).
- **🛠 Tools → 🐳 Containers…** in an SSH terminal: for its host, reusing
  the same connection.
- The arrow of **💻 Local terminal** → **🐳 Containers on this computer…**

It shows what runs on that host, with the tools it has:

- **Docker and Podman**: name, image, status, ports and age of each
  container. **Show stopped ones too** adds the stopped ones. The TCP ports
  a running container publishes (`0.0.0.0:8080->80/tcp`) can be clicked:
  they open in the browser that goes out through that host, or in yours if
  they are this computer's containers.
- **Kubernetes**, if `kubectl` is there: the current context in view and a
  **Namespace** selector (the context's, "(all)" or a specific one). Each pod
  shows its status, how many containers are ready, its restarts and its
  age, with its containers below.
- Whatever is not installed does not appear; if there is nothing, it says
  so. The "filter…" box searches names, images, statuses, ports and
  namespaces, and **⟳ Refresh** asks again.

On each container:

- **💻** opens a shell inside it, in a tab (with `bash` if it has it;
  otherwise `sh`). It is titled "container @ host", carries its host's
  color, background and safeguards, and is a normal terminal: search,
  logging, broadcast and split view. **⟳ Reconnect** goes back in, and
  **Duplicate** and **🗗 Another console here** open another shell in the
  same container; the latter always over the existing connection (for
  containers on another host).
- **📄** opens its log in a tab: the last 200 lines and whatever keeps
  arriving. `Ctrl+C` or closing the tab stops it.
- **▶ ⏹ ⟳** start, stop and restart (Docker and Podman), with
  confirmation.

**Use sudo for docker/podman** (in the window and in the host's settings,
"Advanced") is for servers where the user is not in the `docker` group.
`sudo -n` is used: if sudo asks for a password, the window says so and does
not sit waiting (allow it without a password or add the user to the group).
`kubectl` always runs without sudo.

### Links, highlighted words and activity notices

- **Links**: `http://`, `https://`, `ftp://` and `www.…` addresses that
  appear in the terminal are underlined on hover and open in the browser
  with **one click**, or with the right button (**🔗 Open link** / **Copy
  link**). A link split across two rows is recognized whole. Those the
  server itself marks with their own text are covered in "Links with their
  own text (OSC 8)".
  - Double and triple click still pick the word and the line, and dragging
    selects, also from a link. If something is selected, the click only
    clears the selection.
  - If you prefer **Ctrl+click** (`Cmd` on macOS), uncheck **⚙ Settings →
    Highlighting and links → Open links with one click**. Ctrl+click always
    opens, whatever the checkbox says.
  - If the program on the server uses the mouse (htop, mc…), the click
    belongs to it: **Shift+click** opens the link.
  - If the text looks like another address, or the address has a user name
    before the host (`https://bank.example@other.example`), you are asked
    before it opens and shown where it really goes.
- **`localhost` is the server's**: what a server prints as
  `http://localhost:3000` is its own, not your computer's. In a connected
  SSH terminal, `localhost`, `*.localhost`, `127.x.x.x`, `[::1]` and
  `0.0.0.0` open in the [browser that goes out through that
  host](#browser-tunnelled-through-the-server).
  - On hover you see which host it will go out through. If you have jumped
    from it to another machine with `ssh`, the `localhost` printed by that
    other one is looked up on the tab's host. The same goes for a
    container's, in its shell or in its logs: it is reached if the container
    publishes that same port.
  - If you already have a local tunnel open to that port, that one is used,
    with your usual browser.
  - For any other address, **🌐 Open through this server**, in the
    right-click menu, opens it through the server.
  - Without a compatible browser, it opens with the system's and you are
    told.
  - In local, serial and Telnet terminals, and in recordings, the system's
    browser is always used.
- **Highlighted words**: `error`, `failed`, `denied`… are shown in red;
  `warning`, `timeout`… in yellow; `ok`, `success`, `done`… in green. In
  **⚙ Settings → Highlighting and links** you can change those rules, add
  others (see "Highlighting rules") or switch it all off. Whatever the
  server has already colored is left as it is, and nothing is painted inside
  a web address.
- **Activity**: a terminal tab that receives output while you are looking at
  another one is highlighted; if the bell has also rung, it shows a 🔔. Also
  highlighted are the tab of a followed file, when lines arrive, and that of
  a file browser in which a file edited outside is not uploaded because it
  has changed on the server. The highlight goes away when you open the tab,
  and it can be turned off in **⚙ Settings → Appearance → Tabs**.

### Highlighting rules

**⚙ Settings → Highlighting and links** has a list of rules: each one looks
for something and paints it in one color, in the terminals and in
**📜 Follow**. **➕ Add rule** offers four kinds:

| Rule | What it paints |
|------|----------------|
| **Words** | Words or phrases separated by commas, only when they are whole |
| **IP addresses** | IPv4 and IPv6, or just one of the two, with their `/24` or `%eth0` if they carry one |
| **MAC addresses** | `00:1a:2b:3c:4d:5e`, `00-1A-2B-3C-4D-5E` and `001a.2b3c.4d5e`, and the way macOS writes them, without the leading zero (`0:1c:42:0:0:8`) |
| **Regular expression** | Whatever matches it. **Templates** inserts one for IPv4 addresses, MAC addresses, UUIDs or date and time, for you to adjust |

None of them is case-sensitive. A time, a key fingerprint, a UUID or a
`std::vec` is not mistaken for an address.

**The color.** A new rule starts with a color that no other rule uses.
Pressing the color button opens a panel with the theme's six colors (they
change with it), eight fixed ones, a picker for any other and a field for
the code (`#3fa7d6`). If the chosen color barely stands out from the
terminal background, a ⚠ appears next to it, but your choice is kept.

**The order.** If two rules clash, the earlier one wins: ⬆ and ⬇ move them
up and down. **Reset** goes back to the three factory rules, and asks before
deleting yours. There is room for 32.

**Test with.** Below the list there is a sample line, painted the way a
terminal would show it: type or paste over it whatever you want to try.

**Regular expressions:**

- They ignore case; `(?-i)` at the beginning changes that.
- They do not support `(?=…)`, `(?!…)`, `(?<=…)` or `(?<!…)`, references
  such as `\1`, or classes such as `\p{L}`.
- One that is not well formed is saved but paints nothing, and says why in
  red below it. The other rules keep working.
- They have limits so that a bad one cannot slow the window down: 500
  characters, the first 2000 of each line and a few milliseconds every time
  the screen changes. One that keeps using them up is turned off until you
  change it, press **Try again** or restart GodRemote.

The rules are synced with the other settings. A computer running 0.15 does
not paint the addresses or the expressions (it shows them as text, with a
marker such as `{{ip}}`), but it does not lose them.

### Clipboard from the server (OSC 52)

Programs on the server (vim, tmux, neovim, `osc52`…) can copy text to this
computer's clipboard, and the status bar tells you: "The server copied N
characters to the clipboard". The server can never read it: read requests
are not answered. It works in SSH, Telnet, local and serial-port terminals.

In **⚙ Settings → Terminal → Terminal: server clipboard and commands → Clipboard from
the server (OSC 52)** you choose:

- **Allow** (the default).
- **Ask**: "📋 The server wants to copy N characters to the clipboard"
  appears above the terminal, with the first line and the **Allow** and
  **Don't allow** buttons. It does not block the keyboard.
- **Don't allow**: you are told only once per tab.

Inside tmux, `set -g set-clipboard on` is needed in the server's
`~/.tmux.conf`: with the default (`external`), tmux does not pass it on.

### Links with their own text (OSC 8)

- Text that the server marks as a link is shown underlined, fainter than the
  link under the pointer.
- It opens with **one click** or with **🔗 Open link** / **Copy link** on the
  right button, like the other links. Only `http`, `https` and `ftp`; the
  rest (the `file://` ones from `ls --hyperlink`, `javascript:`, `ssh://`…)
  stays as plain text.
- On hover you see the **real** address. If the text looks like another
  address, you are warned: "⚠ The text says “bank.example”, but the link
  goes somewhere else". And when you click it, you are asked before it
  opens.
- Links follow the text when scrolling, when resizing and in the
  scrollback.
- If **⚙ Settings → Highlighting and links → Recognize web
  addresses** is unchecked, there are no OSC 8 links either.
- Inside tmux (3.4 or later),
  `set -as terminal-features ',xterm-256color:hyperlinks'` is needed in the
  server's `~/.tmux.conf`.

### Moving between commands (OSC 133)

If the shell marks its commands:

- **Ctrl+Shift+⬆** and **Ctrl+Shift+⬇** jump to the previous or next
  prompt, which ends up at the very top. They are also in the right-click
  menu (**⬆ Go to the previous prompt**, **⬇ Go to the next prompt**) and in
  the palette.
- **Copy the output of the last command** (right-click menu and palette),
  and **Copy the output of this command** when right-clicking on a command.
- A mark in the left margin of each prompt says how its command finished:
  green with code 0, red with any other. On hover: "The command failed (code
  2)". It is removed in **⚙ Settings → Terminal → Terminal: server clipboard and
  commands → Mark in the margin how each command finished**.
- Without marks, those menu entries are disabled with a tooltip, and the
  shortcut explains in the status bar how to turn them on.

fish 4 and PowerShell mark their commands on their own. For bash and zsh,
add the matching snippet at the **end** of the startup file on the machine
where the shell runs (the server or, for a local terminal, this computer).
Both can be read several times without duplicating anything and do not
change `$?`.

For bash (`~/.bashrc`, bash 4.4 or later):

```bash
# GodRemote: the shell marks its commands (OSC 133). At the end of ~/.bashrc.
if [[ $- == *i* ]]; then
  __godremote_osc133() {
    local s=$?
    printf '\e]133;D;%s\a' "$s"
    return $s
  }
  [[ $PROMPT_COMMAND == *__godremote_osc133* ]] ||
    PROMPT_COMMAND="__godremote_osc133${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  [[ $PS0 == *'133;C'* ]] || PS0='\e]133;C\a'"$PS0"
  [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
fi
```

For zsh (`~/.zshrc`):

```zsh
# GodRemote: the shell marks its commands (OSC 133). At the end of ~/.zshrc.
if [[ -o interactive ]]; then
  __godremote_osc133_precmd() { print -n "\e]133;D;$?\a" }
  __godremote_osc133_preexec() { print -n "\e]133;C\a" }
  (( ${precmd_functions[(I)__godremote_osc133_precmd]} )) ||
    precmd_functions=(__godremote_osc133_precmd $precmd_functions)
  (( ${preexec_functions[(I)__godremote_osc133_preexec]} )) ||
    preexec_functions+=(__godremote_osc133_preexec)
  [[ $PS1 == *'133;A'* ]] || PS1=$'%{\e]133;A\a%}'"$PS1"$'%{\e]133;B\a%}'
fi
```

With these marks the command-finished notice and the command history are
exact too (see "Triggers and command-finished notice" and "Command
history").

### Images in the terminal (sixel, kitty and iTerm2)

Programs on the server or in the local shell can show images inside the
terminal with any of the three usual protocols: **sixel**, the **kitty
graphics protocol** and **iTerm2**'s. It works over SSH, Telnet, the local
terminal and serial ports; in the split view, each pane shows its own.

- The image stays in the cell where the cursor was. The cursor moves as in
  xterm with sixel (to the line below) and as in kitty or iTerm2 with the
  other two (to the right of its last row).
- It scrolls with the text and the scrollback. When the font size changes it
  keeps the cells it covers.
- It goes away when its whole visible area is erased (`clear`, Ctrl+L…),
  when it falls off the scrollback, with **Clear scrollback** (the ones in
  the scrollback), with `reset` and when leaving the alternate screen (vim,
  less… have their own). If a program erases just one line, the image stays;
  text written over it is shown on top.
- Right-click on an image: **Copy image** (to the clipboard, as an image)
  and **Save image…** (as PNG).
- Recordings (`.cast`) keep the images and the player shows them.
- Turn them off in **⚙ Settings → Terminal → Terminal: images → Show images in the
  terminal (sixel, kitty, iTerm2)** (on by default). When off, images are
  dropped and the terminal doesn't announce sixel support. It is synced.

The terminal reports its size in pixels to the local pseudo-terminal and to
the SSH server, like xterm or kitty, so tools know how big a cell is; it also
answers `CSI 14 t`, `CSI 16 t`, `CSI 18 t` and XTSMGRAPHICS, and announces
sixel in DA1. With `TERM=xterm-256color` no tool guesses the protocol, so you
have to tell it:

```bash
chafa -f sixel photo.jpg     # or -f kitty, -f iterm; -s 40x20 sets the size in cells
img2sixel photo.jpg          # libsixel-bin package; -w 400 sets the width in pixels
timg -ps photo.jpg           # sixel; -pk kitty, -pi iTerm2
```

Inside tmux:
- **sixel** works with tmux 3.4 or later built with sixel (like Ubuntu
  24.04's): tmux redraws the image itself.
- **kitty and iTerm2** need `set -g allow-passthrough on` in the server's
  `~/.tmux.conf`; tmux doesn't know about those images, so it may cover them
  when it redraws. `chafa -f kitty` inside tmux uses Unicode placeholders,
  which GodRemote doesn't understand: there, use `chafa -f sixel`.

### Triggers and command-finished notice

**🛠 Tools → Triggers**, in the top bar (or "Triggers" in the palette),
manages rules of the kind "when this text appears in a terminal's output, do
something":

- **Text**: literal or, checking *Wildcards*, with `*` (any text) and `?`
  (one character); `\*` and `\?` are the signs themselves. It is
  case-insensitive unless asked otherwise. "Test with" says whether a sample
  line would fire the rule.
- **Scope**: all terminals (local ones too), a folder (including the
  temporary connections opened with its settings) or a host.
- **Notify**: a notice in the application's status bar and a ❗ mark on the
  tab if you are not looking at it; *with bell* the mark is 🔔 and, if
  GodRemote is not in the foreground, it asks for attention in the taskbar.
- **Send a text** (answering `y` to a question): it has to be checked and
  confirmed, and the rule is flagged in the list with "⚠ SENDS TEXT". It is
  written like a snippet (a line break is Enter). Every answer is announced.
- **Cooldown**: seconds before the rule can fire again in the same terminal
  (minimum 2 s if it sends text).

Safeguards: what you type or paste, and what a snippet or a trigger sends,
does not fire anything (the line being typed on is not looked at until it
ends, and what a trigger sends is ignored if it reappears within the next
5 s). A rule that sends text only answers the line where the cursor is
waiting, once it has been still for a moment: never what scrolls past in a
listing, nor a full-screen application. Only one rule answers per question,
a rule whose answer contains its own text cannot be saved, and one that
answers more than 6 times in a minute is paused in that tab.

**Long commands**: in the same window, "Notify when a command lasting more
than N s finishes in a tab I am not looking at" (enabled, 30 s). If the
shell marks its commands (OSC 133: fish 4, PowerShell in Windows Terminal,
bash or zsh with the snippets from "Moving between commands" or with the
integration of kitty, WezTerm, iTerm2…) the notice is exact and says whether
it ended with an error. Otherwise it is inferred:
Enter was pressed, that much time passed until the last output and then
there is silence with the cursor on something that looks like a prompt or a
question.

### Recording and replaying sessions

- **🎬 Record**, in each terminal's header (also in **🛠 Tools** and in the
  palette), saves the session with its timing as **asciicast v2** (`.cast`,
  the asciinema format). What is recorded is what the terminal shows and its
  size changes, not what is typed. It starts with whatever is on screen,
  goes to the log folder and stops by itself on reaching 1 GB. In
  **⚙ Settings → Files and logs → Session logging** you can ask for all sessions to always be
  recorded.
- **🛠 Tools → Play a recording…** opens a `.cast` of its own or from
  asciinema (versions 2 and 3) in a window; the menu lists the latest
  recordings in the folder. It has play/pause (Space), back to the beginning
  (Home), a position bar (arrow keys: ±5 s), speed from 0.5× to 8× and "Skip
  silences" (no pause lasts more than 2 s, or whatever the recording
  recommends). The terminal is shown at the recorded size, shrinking the
  font if it does not fit. Several can be open at once.

### Command history

GodRemote remembers the commands you run on each host in the tree (local
terminals share one history). The **🕘** button in the terminal header,
**🛠 Tools → Command history** or the palette open a window with a search
box: Enter or a double-click **types** the command in the active terminal
without running it, Shift+Enter (or ▶ Run) runs it, and it can be copied or
deleted. The last 40 of the active tab's host also appear in the palette
("History").

- What is noted down is what the terminal **shows** when Enter is pressed,
  without the shell prompt; never what is typed. A password typed without
  echo is not saved. Neither are answers to questions (lines ending in `:`,
  `?` or `[y/N]`), anything masked with asterisks, or commands that start
  with a space.
- With OSC 133 the prompt is known exactly and only the shell's commands are
  noted down. Without it, the prompt is whatever was in front of the cursor
  when typing began or, as a last resort, it is recognized by its shape
  (`$ `, `# `, `> `…).
- In the same window: stop remembering those of that host, turn off the
  whole history, change the maximum per host (500; from 20 to 5000) and
  delete the history of one host or all of it. The history of a host deleted
  from the tree is forgotten on startup.

### Credential vault

**🔐 Vault** stores passwords, passphrases and TOTP secrets (the
second-factor ones) encrypted with a master password. Besides creating,
unlocking, locking and changing the password:

- **View stored secrets…** lists each secret with its owner (the host or the
  folder) and lets you delete it. To view or copy a value you have to enter
  the master password again. Secrets of hosts that no longer exist are
  marked and can be deleted in one go. The saved credentials are there too
  (see "Saved vault credentials").
- **Locking**: **⚙ Settings → Vault and security → Vault locking** has two
  options:
  - **Lock the vault after [N] min of inactivity** (by default, 15 minutes
    with no keyboard or mouse activity in GodRemote, minimized or not);
  - **Lock the vault only when GodRemote closes**: then nothing else locks
    it by itself (GodRemote does not watch for sleep or the screen lock).

  Bitwarden and the KeePass databases are locked along with the vault. You
  lock it by hand with **🔐 Vault → Lock** or from the palette. Locking the
  vault never closes open sessions. Settings from earlier versions are read
  the same way: the inactivity lock turned off amounts to "only when
  GodRemote closes".

### Unlocking the vault with this computer

It stores the master password in the system's secure store so that you do
not have to type it. It is off by default and can be turned on in two ways:

- In the **🔐 Unlock vault** and **🔐 Create credential vault** dialogs, the
  checkbox **Use Windows Hello (fingerprint, face or PIN) next time** (on
  Linux, **Save it in the desktop keyring so you don't have to type it
  again**; on macOS, **Use Touch ID next time**). It only appears if the
  system allows it. When you open the vault with the password, it is turned
  on (on Windows, Hello asks you to confirm it once).
- In **⚙ Settings → Vault and security**, the option **Unlock the vault with
  Windows Hello (fingerprint, face or PIN)** (on Linux, **… with the desktop
  keyring**; on macOS, **… with Touch ID**): when you check it, with the
  vault open, you type the **Master password** and press **Turn on**. If the
  system does not allow it (Windows Hello not set up, no keyring…), it is
  disabled and the reason is shown below.

Once it is on:

- Every time **🔐 Unlock vault** appears (on startup, or when unlocking after
  the inactivity lock), the system is asked to open it (on Windows, as soon
  as the GodRemote window has the focus). If that fails or is cancelled, the
  dialog says why, offers **🔓 With Windows Hello** (**🔓 With the keyring**,
  **🔓 With Touch ID**) to try again and lets you type the password as
  usual.
- **Forget on this computer** (or unchecking the box) deletes what is
  stored. Changing the master password updates what is stored, or deletes it
  if it cannot; if what is stored has gone stale because the password was
  changed on another computer, you are told and it is replaced with the one
  you type.
- Next to the checkbox, a sentence says what you gain and what you give up:
  whoever can use your session on this computer will be able to open the
  vault. It is a per-machine setting: it is not synced.
- **Linux**: the desktop keyring (Secret Service), with `secret-tool`. It is
  protected by the session; there is no fingerprint. Without a keyring, the
  option is disabled, with the reason.
- **Windows**: Windows Hello as a gate for the application; the secret is
  encrypted with DPAPI in `vault-unlock.dpapi`, next to the vault, and
  protected by the Windows account.
- **macOS** (experimental): Touch ID or the Mac password, and the secret in
  the user's keychain.

### Saved vault credentials

A named password (or passphrase) and, optionally, its user, encrypted in
the vault, which several hosts and folders can use at the same time. For
example, "Domain administrator" or "production root".

- **Creating and managing them**: **🔐 Vault → View stored secrets… → Saved
  credentials → ➕ New credential…**. Each one has **✏** (rename, change the
  user or the password) and **🗑** (delete it, warning which hosts use it;
  they go back to "Vault or ask"). Clicking "N hosts or folders" shows who
  uses it. **Show** and **Copy** ask for the master password again, like the
  other secrets.
- **Using them**: in the host's settings, "Password" row (or the key's
  passphrase), choose **Vault credential** and then the credential. The same
  in the folder, in **✏ Edit folder… → Values for the hosts in this folder →
  Define the SSH authentication**.
- **From a host's settings**: **Save as a vault credential…** creates a
  credential with the host's password (typed or already saved), and the host
  starts using it.
- **Reusing the password already saved for another host**: the **Vault
  credential** drop-down shows the **Named credentials** at the top and
  **Saved for other hosts** below, with the password or passphrase that each
  host or folder has saved in the vault.
  - Each one shows its name and `user@host`; a folder's, with how many hosts
    inherit it. With repeated names, with its path in the tree ("Client A /
    web"). The secret is never shown.
  - With 8 or more, the drop-down has a search box (by name, `user@host`,
    path, the hosts that inherit from a folder or `#tag`: the host's own or,
    for a named credential, those of whoever uses it).
  - KeePass master passwords, TOTP secrets and the passwords of the proxy,
    the sync or the shared folders are left out. Hosts that already use a
    credential show up as that credential.
  - When you pick one, a **Credential name** (the host's or the folder's)
    and a **User** (the source host's) are proposed, with two buttons:
    - **Turn into a shared credential** (the usual): creates the credential
      right away, the source host starts using it and its own copy is
      deleted, so that there are not two that drift apart. Changing it later
      changes it for both. Picking the same one twice does not create
      another.
    - **Copy the password only**: this host keeps its own, independent copy.
  - From hosts in a folder shared with you or in an inventory folder you can
    only copy.
- **In the vault viewer** (**🔐 Vault → View stored secrets…**), each host's
  or folder's password has **Turn into a credential…**: you are asked for a
  name and a user and the host starts using the credential, which can then
  be picked for other hosts.
- Converting follows a safe order: the credential is created first, then
  the tree is saved with the source host pointing to it, and only then is
  its own copy deleted. If something fails halfway, the host is never left
  without a password (at worst there are two identical copies, and you are
  warned).
- The host's settings only store the identifier, so changing the credential
  changes it for everyone that uses it. If the host has no user, the
  credential's is used.
- It works for SSH (password and passphrase), SFTP, FTP, RDP (built-in and
  external, except `mstsc`) and VNC. It does not apply to Telnet: GodRemote
  does not type passwords in Telnet.
- With the vault locked, connecting or reconnecting a host that uses one
  first asks you to unlock it. With **Continue without the vault**, the user
  and the password are asked for.
- What you type when it fails is not offered for saving: the credential is
  changed in the vault.
- It does not travel in shared folders, neither when publishing nor when
  receiving. Sync carries it along with the vault.
- The connection diagnostics say "Password: from the vault credential "X"";
  the name is hidden when hiding names.

### Private keys pasted into the vault

Besides a password, a vault credential can hold **the text of a private
key**: there is no need to generate it or to keep a loose file on disk.

- In the host's form, with **Authentication ➡ Private key**, you choose between
  **In a file** and **Pasted into the vault**. With the second one, a
  drop-down lists the keys already in the vault and the **🔑 Paste a key…**
  button opens a form with the key's name and a box to paste its text. As
  you type, GodRemote says what kind of key it is ("ssh-ed25519, encrypted
  (OpenSSH)") and its fingerprint, or why the text is not valid. If it is
  encrypted, it asks for its passphrase and checks that it opens before
  saving anything. When the form is saved, the key goes into the vault
  encrypted and the host uses it.
- Under **🔐 Vault ➡ View stored secrets…**, the **🔑 Paste a private key…**
  button creates one without going through any host's form; each key can be
  shown with **Show** (after repeating the master password, as always),
  copied with **Copy the key**, renamed or changed (✏) and deleted (🗑), and
  you can see how many hosts use it.
- **Several hosts can use the same key**: changing it in the vault changes it
  for all of them.
- OpenSSH, PEM and PuTTY (`.ppk`) are accepted. On connect, the key comes out
  of the vault **in memory**: it is not written to disk, nor to a temporary
  file, nor passed on a command line.
- Like the other vault credentials, it **does not travel in shared folders**
  (it does travel in syncing, which carries the whole vault) and **does not
  appear in the diagnostics report**: there it only says "Private key: pasted
  in the vault, in credential «…»".

### KeePass passwords

In the host's settings, the "Password" row (or the private key's
passphrase) offers **Vault or ask** (as always), **Vault credential**,
**From KeePass** or **From Bitwarden**. With KeePass:

- You enter the `.kdbx` file (📂) and, if the database uses one, a key file.
- **Choose entry…** opens the "Entries of 'database'" window: it asks for the
  **Master password of the KeePass database** (with the **Save it in the
  GodRemote vault** checkbox, unchecked by default) and lets you search by
  title, group, user or `#tag` (those the entry and its groups have in
  KeePass).
- The entry's identifier is stored, so it can be renamed or moved in
  KeePass. The settings show its path, "Group / Title".
- **If the entry has a TOTP, use it as the second factor** uses the entry's
  TOTP, unless the host has its own secret under "Second factor".
- With a private key, the entry's password is used as the key's passphrase.
- The same in **✏ Edit folder… → Values for the hosts in this folder →
  Define the SSH authentication**.

When connecting:

- The first time, you are asked "Master password of the KeePass database
  'x.kdbx'". It is remembered while GodRemote stays open and the vault does
  not lock, and it can be saved in the vault.
- If the host has no user, the entry's user is used.
- It works for SSH, SFTP, FTP, RDP (built-in and external client, except
  `mstsc`) and VNC. The status bar shows "Credentials read from KeePass
  ('…')".
- If the database is not there, the master password is wrong or the entry no
  longer exists, "KeePass could not be used: …" appears and you are asked as
  usual.
- GodRemote never writes to the `.kdbx`.

The path of the `.kdbx` is synced as text, like that of a private key, and
databases missing on a computer are noted under "Latest notices". In shared
folders the KeePass reference is neither published nor accepted, and the
backup does not include the `.kdbx`. In the vault's **View stored
secrets…**, the saved master password appears as "KeePass: x.kdbx — KeePass
master password".

### Bitwarden passwords

As with KeePass, a host's user, password and TOTP code can come from a
Bitwarden entry (or from your own server, such as Vaultwarden). GodRemote
uses the official `bw` tool and only reads: it never changes the Bitwarden
vault. It does not talk to the server on its own, nor does it use
`bw serve`, which opens a local API without authentication.

- **Setting up `bw`**: install it (`npm install -g @bitwarden/cli`) and log
  in once in a terminal with `bw login`; with your own server,
  `bw config server https://your-server` first. GodRemote does not log in,
  because it may ask for two-step verification: if nobody is logged in, it
  says so and offers **Open a terminal with "bw login"** (in a local terminal
  tab; when you are done, **Retry**).
- **⚙ Settings → Vault and security → Bitwarden → bw tool**: the path of `bw` (or 📂 to choose
  it); empty, the one in the PATH. It belongs to each machine and is not
  synced. **Check** shows the version, the server, the account and whether
  it is locked; if GodRemote unlocked it, **Lock Bitwarden** appears.
- **Choosing the entry**: in the host's settings, the "Password" row (or the
  private key's passphrase) → **From Bitwarden** → **Choose entry…**. The
  same in **✏ Edit folder… → Values for the hosts in this folder → Define
  the SSH authentication**.
  - The "Bitwarden credentials" window opens. If Bitwarden is locked, it
    first asks for the master password.
  - Then, a search by name, user or address. Only login entries are shown,
    with their user and addresses; never the password. **🔄** fetches the
    latest from the server (`bw sync`).
  - Only the entry's identifier and its name are stored in the settings, so
    it can be renamed or moved in Bitwarden.
  - **If the entry has a TOTP, use it as the second factor** (in SSH) uses
    its TOTP key (base32 or `otpauth://`): GodRemote computes the code and
    answers only the second factor, unless the host has its own secret under
    "Second factor".

When connecting (SSH, SFTP, FTP, RDP —built-in and external client, except
`mstsc`— and VNC):

- The entry is read only once and its password is used (with a private key,
  as the passphrase), and its user too if the settings have none. The status
  bar shows "Credentials read from Bitwarden ("…")".
- If Bitwarden is locked, its master password is asked for in a GodRemote
  dialog, with no option to save it. An entry marked in Bitwarden to ask for
  the master password again asks for it every time it is used.
- If something fails, "Bitwarden could not be used: …" appears with the
  reason, and you are asked for the password as usual.

GodRemote runs `bw lock` when its vault locks (also after inactivity), after
the same number of minutes without activity if there is no vault open, and
when it closes. In shared folders the Bitwarden reference is never published
or accepted. How the master password and the `bw` session key are handled is
described under "Security".

### Becoming root in the terminal

A connected SSH terminal's header has **⬆ Become root**: it types `sudo -i`
**over the session that is already open**, without opening another
connection.

- If `sudo` asks for no password (or already had its own saved), the root
  shell opens right away. If it asks, GodRemote asks for it in a window
  —like the file browser's sudo mode— and sends it **through sudo's own
  input**, which reads it with the echo off: it never goes on a command line
  or into a file, and it is **not saved** anywhere. It does not go through
  macro recording, broadcast, the command history or the session log either.
  If sudo stops waiting for it while the window is open (`passwd_timeout`),
  the window goes away by itself, nothing is typed and the status bar says so.
- To really know whether the shell is root's, nothing is guessed from the
  prompt: it is asked with `id -u`, whose answer can only be a number. That
  is why you see the two lines GodRemote types in the terminal (`sudo -p … -i`
  and the `printf` of the check).
- While the tab is root, the header warns with **⚠ root** and there is a
  **⬇ Leave root** button, which types `exit`. The warning also goes away when
  you leave by hand (with `exit`, `logout` or Ctrl+D) and on reconnect.
- **🗗 Another console here** from a tab that is root opens the new one with
  the usual user.
- If the user has no sudo, if the password is wrong or if what happened cannot
  be worked out, it is said plainly in the status bar (with whatever sudo
  wrote, trimmed and without control characters) and **the terminal stays as
  it was**.
- The button is not there in a local terminal, in Telnet or on a serial port,
  and it is disabled while an application owns the terminal (an editor,
  `htop`…).

### Dropping files onto a terminal's tab

Drop files or folders from the system's file browser **onto an SSH terminal's
tab** and they are uploaded **to the folder the terminal is in** (the same one
used for "Follow the terminal"). While you drag over it you see a frame with
the destination path.

- The upload goes the same way as the file browser's: an SFTP session **over
  the SSH connection the terminal already has** (no other one is opened) and
  the same upload commands, with their progress under the header, their **🗙**
  to cancel each one and the same question about what to do when the
  destination already exists (**Overwrite**, **Continue where it left off**,
  **Skip**, and "do the same with the rest").
- When it finishes it says **what was uploaded and to which folder**.
- If the shell does not say which folder it is in, **nothing is guessed**: you
  are asked, and the home folder is offered.
- In a local terminal, in Telnet or on a serial port the drag is not accepted.

### Local terminal

**💻 Local terminal** opens the shell chosen in **⚙ Settings → Terminal → Local
terminal** (by default, the system's). The arrow next to it offers the other
shells found on the computer (PowerShell, cmd, WSL and Git Bash on Windows;
bash, zsh, fish… on Linux and macOS) to open one for a single tab. In the
settings you can also type any command, for example `wsl.exe -d Ubuntu`.

### SFTP: selecting, errors and sudo

**Selecting several with the mouse.** In the browser's lists (this
computer, the tab's server and the one on the left; also in FTP, which
shares the browser):

- **Dragging over the empty space** draws a selection rectangle and marks
  whatever it touches. With **Ctrl** or **Shift** held at the start, it
  adds to what was already marked. Dragging **from on top of a file** is
  still drag and drop to transfer it.
- **Shift+click** marks the range from the last one clicked, **in the order
  shown** (the sorted and filtered list, not the internal order). The
  anchor does not move, so the range can be stretched and shrunk.
  **Ctrl+click** adds and removes one at a time, and **Shift+Ctrl+click**
  adds the range.
- **Ctrl+A** marks everything visible in that pane; **Escape**, or a click
  on the empty space, clears it.
- The right-click acts on the selection: if the entry clicked was not in it,
  it becomes the only one marked. On the empty space it clears the
  selection: that menu belongs to the folder shown.

**What the errors were.** When an operation leaves failures, the notice at
the bottom is underlined and **can be clicked**: it opens **"What went
wrong"**, with each file and its error and a **Copy** button that puts it
all on the clipboard. Hovering the notice already shows the first reasons,
and **with a single failure the reason is in the notice itself** ("Nothing
was copied, 1 failed: Permission denied"). Deleting several items no longer
stops at the first failure: it deletes what it can and keeps each reason.
What the servers write is trimmed and stripped of control characters.

**Elevation with sudo.** In a pane showing a server over SFTP, the **sudo**
button on the toolbar turns the mode on: another `sftp-server` is opened
**as root** over the same SSH connection and **everything that pane does**
goes through it (listing, entering, reading, writing, deleting, renaming,
permissions and the transfers). While it is on, **⚠ with sudo** is shown
next to the server's name and the button is highlighted; the same button
turns it off.

- If `sudo` asks for no password for the `sftp-server`, it turns on without
  asking, even if it asks for one for everything else. If it asks for one for
  that too, GodRemote asks for it in a window and sends it over standard
  input, never on the command line nor in a file. **It is not stored**: it is
  used to open the session and then forgotten. When the mode is turned off,
  nothing is left.
- If the user has no sudo, if sudo does not let them run the `sftp-server`, if
  the password is wrong or if OpenSSH's `sftp-server` is not on the host, it
  says so clearly and the browser stays as it was. In FTP the button does not
  appear.
- Copies between the two panes carry each pane's mode. Copying to a server
  that is not open in a pane ("🔀 Copy to another server…") does **not**
  use sudo: it opens its own session and writes as the user.

**Editing, following and comparing as root.** With sudo mode on in a pane,
whatever you open from it with **📝 Edit here**, **📜 Follow** or **🔍 Compare
with the other pane…** is also opened as root (and so is "Edit a remote
file…" from the palette, with that browser in front). With the mode off,
everything runs as the connection's user: nothing is elevated on its own.

- **It is always visible**: the header carries the **⚠ as root** mark and
  the tab starts with **⚠ root**, in its own window too. In a comparison,
  only the side that is root carries the mark.
- **The password is not asked for again** while the pane stays elevated. If
  the mode is turned off or the connection drops, sudo asks again when it is
  needed (on saving, copying or following again), and the question says
  which file and which host it is for. If it fails, it is not repeated on
  its own.
- **Saving** keeps the owner, group, permissions, SELinux context, ACLs and
  extended attributes. You end up with either the whole new file or the old
  one: a root file is never overwritten in place. A symbolic link stays a
  link.
- **If the connection is lost or sudo is turned off** with unsaved changes,
  what you wrote stays in the tab, you are told, and **Save** asks for
  permission again.
- Closing the browser does not close what was opened from it: the root
  session lasts until the last of those files is closed. Turning sudo mode
  off does end it for all of them.
- A file followed as root does not reopen on its own: its tab comes back
  **stopped**, with **▶ Follow as root**.

### SFTP: drop, permissions, resume and sync

- **Dropping inside a folder**: when dragging something from one pane to the
  other, the folder under the pointer is highlighted (painted with the
  selection color, with a frame, and its icon open 📂) and whatever is dropped
  goes **inside it**, without entering it first. Next to the pointer you
  always see where it is going: `file.txt ➡ 📂 reports`.
  - If the pointer is not over a folder (over a file, in the empty space of
    the list or anywhere else in the pane), it is dropped in the folder that
    pane is showing, as always: then the whole pane is highlighted and its
    full path appears next to the pointer.
  - It works for everything that could already be dragged: uploading,
    downloading, copying between two servers, in SFTP and in FTP, and with the
    left pane set to another server. With several items selected, they all go
    to the same folder.
  - A **link that points to a folder** looks like a folder and works too: what
    you drop ends up wherever the link leads, because the server resolves the
    destination. A link to a file (🔗) is not a destination.
  - Nothing else changes: the progress, the cancellation, the question of what
    to do if the destination already exists and the detail of the errors
    ("What went wrong"), which is where, for example, a destination folder
    with no write permission shows up.
- **Drag and drop**: drop files or folders from the system's file browser
  onto the SFTP tab and they are uploaded to the remote folder you are
  viewing, with the usual progress and cancellation.
- **Permissions**: the remote list shows the permissions (`rwxr-xr-x`).
  Right-click → **Permissions…** opens the nine checkboxes and the value in
  octal or as text; on a folder it can also be applied to all its contents.
- **If the destination already exists**, you are asked file by file (inside
  folders too): **Resume** continues from where it stopped when the
  destination is smaller than the source, **Replace** or **Skip**, with the
  option of applying it to all.
- **Sync…** compares the local folder with the remote one (with their
  subfolders, by size and date) and shows the **plan** before touching
  anything: what is uploaded, what is downloaded, what is the same and what
  exists on one side only. There are three modes (local → remote, remote →
  local and both ways) and a separate checkbox, unchecked, to **delete**
  from the destination what is extra (only in the one-way modes, with the
  number of files in view). The copies keep the date, so a second pass finds
  nothing to do.

### SFTP: copying between servers, comparing folders and bookmarks

- **Another server in the left pane**: the left pane shows **🖥 This
  computer** or, if chosen with the button in its header, another saved
  server: any SSH or SFTP host in the tree, and FTP in the full edition.
  - The picker has the tree's search, also by `#tag` (Enter opens the first
    match), and puts **⭐ Favorites** and **🕘 Recent** at the top.
  - It connects as when opening its SFTP: jump hosts, outbound proxy, server
    fingerprint, vault, KeePass or Bitwarden and second factor.
  - It starts in the host's initial folder or, while GodRemote stays open,
    in the last one seen for it.
  - That pane works the same as the right one: browsing, the path,
    **➕📁**, **✏**, **🗑**, **🔒 Permissions…**, that host's bookmarks,
    sorting and filtering.
  - **🖥 This computer**, in the same picker, takes the pane back to this
    computer. If there are copies running with the server on the left, the
    picker warns you and they are cancelled when switching. Closing the tab
    closes both connections.
  - The tab is called "left 🔀 right" and its tooltip names both hosts. When
    tabs are reopened and in workspaces, the left pane's host and the
    folders of both are remembered.
- **Copying between the two servers**: with **⬅ Copy** and **Copy ➡**, with
  the right-click menu or by dragging from one pane to the other.
  - It goes to the folder shown in the other pane or, if dropped on top of a
    folder in its list, inside that folder. The data goes through this
    computer as a stream, without a temporary file.
  - If both panes show **the same saved host** (two connections to the same
    server), a folder cannot be copied into itself, into one of its
    subfolders —that would never end— or back into the folder it comes from:
    it says so and nothing starts.
  - It has progress, **Cancel**, **Resume** and the usual questions if the
    destination already exists (**Resume**, **Replace** or **Skip**, for one
    or for all), and folders go with all their contents.
  - A file that fails (no permission in the destination, a name that is not
    valid) does not stop the copy. At the end you are told how many failed
    and, hovering over the result, which ones and why.
  - It works SFTP⇄SFTP and, in the full edition, SFTP⇄FTP and FTP⇄FTP.
  - **🔀 Copy to another server…** (right-click menu of the right pane, with
    this computer on the left) opens that same picker: the chosen server
    appears on the left, you go to the destination folder and press
    **⬅ Copy** or drag.
  - **Compare…** and **Sync…** are disabled, with an explanation, while
    there is another server on the left: they work between this computer and
    the server on the right.
- **Sorting and filtering**, in each list (this computer, the server on the
  right and the one on the left): **Name**, **Size** and **Date** sort;
  clicking again reverses the order, and folders always come first.
  **Filter by name…** leaves in view what matches.
- **Compare…** (button in the local pane) compares the local folder with the
  remote one, with their subfolders, without touching anything.
  - Instead of the panes you see a list, or a **Tree**, with the groups
    **Local only**, **On the server only**, **Different** (by size or
    date), **Not compared** (links, special files, a file on one side and a
    folder on the other) and **Identical** (hidden by default). You can
    filter by group and by name.
  - **Also compare the contents (SHA-256)** computes the checksum of the
    files that are on both sides with the same size: here by reading them,
    and on the server with `sha256sum`, over the same SSH connection. That
    reveals the ones with the same size and date but different contents, and
    the ones whose date is all that changed. It can be cancelled and is
    capped at 5000 files and 8 GB per side.
  - Selecting an item shows its details on each side and the buttons to copy
    it to the server or here (**⬆ Copy to the server**, **⬇ Replace
    locally**…); on a folder, what is missing or different inside is
    copied. The copy keeps the date, so afterwards the item shows as
    identical.
  - **⟳ Compare again** repeats the scan and **✖ Close the comparison** goes
    back to the panes.
- **Bookmarks**: the **⭐** at the end of the path bar bookmarks the folder
  you are viewing, with an optional name; if it is already bookmarked (gold
  star), it lets you rename it or remove it. The **🔖** menu next to it lists
  them to go to them, with ✏ to rename and 🗑 to remove.
  - Those of the remote pane belong to the host: they are stored with it,
    travel with sync and are published, sanitized, in shared folders (in the
    ones you follow they are read-only).
  - Those of the local pane belong to this machine: they go in its settings
    and are not synced.
  - At most 40 per host (and 40 local ones).

### SFTP: edit and follow the terminal

- **📝** opens the selected remote file with your computer's editor (the one
  associated in the system, or the one you specify in **⚙ Settings → Files and
  logs**, for
  example `code -w` or `notepad`). Every time you save it, it is uploaded
  automatically; the pane shows the files being edited and when they were
  uploaded. If the file has also changed on the server, it is not
  overwritten: the size and date of each side are shown and you choose
  **Upload mine**, **Fetch the server's**, **Compare** or **Decide later**. If
  you leave them the same when comparing, there is nothing left to decide. The
  copy on this computer is not deleted while it has changes not uploaded. To
  edit it inside GodRemote, see "Remote file editor".
- An SFTP pane opened from a terminal (**📂 SFTP**) can **follow the
  terminal**: it goes to the folder the shell is in. It needs the shell to
  announce it in the window title (the `bash` of Debian, Ubuntu or Fedora
  does so out of the box) or with the OSC 7 sequence.
- **💻 Open terminal here** (right-click a folder on the server, or the empty
  space of the list for the one shown) opens a terminal in that folder over
  the same connection, without logging in again. Also in the left pane when
  it shows another server; not in FTP. It logs in with the normal user even
  if the pane is in sudo mode, and closing the browser does not cut it.
- **📋 Copy the path** (on both sides) copies the full path of what you
  clicked or, on the empty space, of the folder shown. With several
  selected, one per line.

### SFTP: when the connection drops

A file browser that loses its connection reconnects by itself, like the
terminals: the same setting (**⚙ Settings → Connections**), the same waits
and the same reasons not to insist. Meanwhile the tab stays as it was:

- **It says so right there**: "Reconnecting in 4 s (attempt 2 of 6)", with
  **Cancel**, **⟳ Reconnect** and **Diagnose**, and it keeps the last thing
  the server showed in view, grayed out. This computer's pane keeps working.
  With a server in each pane, each one has its own notice and comes back on
  its own; the left one also offers **🖥 Back to this computer**.
- **The same folders are there when it comes back**, with their sorting,
  their filter and whatever still exists of the selection. If the folder is
  gone, the nearest one is shown, and it says so.
- **If a password or a code has to be typed, it does not insist** or bring
  up questions: the button stays there. With the vault locked, it waits for
  you to unlock it.
- **One opened from a terminal** waits for the terminal to come back and
  goes over its connection again.
- **What you have open with 📝 Edit is still watched**: what you save during
  the outage is uploaded when the connection is back.
- **Uploads and downloads cut off by the outage** are not repeated by
  themselves: they are left as failed, with **Repeat** (or **Repeat the
  failed ones**), which lets you **Resume** where they were cut off. A sync
  or a copy between servers is started again from its own place.
- **Sudo mode does not come back by itself**, and it says so: it has to be
  turned on again.

When tabs are reopened, in workspaces and with `Ctrl+Shift+Z`, each browser
also goes back to the folders it was in.

In FTP and FTPS there is no automatic retry, because the drop is not noticed
until the connection is used: it then connects again without leaving the
folder, or you can ask for it with **🔄 Reconnect** in the tab's menu.

### Following a file on the server

Right-click a file in the SFTP browser (in **both panes**, this computer's
too) → **📜 Follow**. **A tab** opens, like a terminal's, and keeps showing
whatever is appended to the file, with the colors of the terminal's
highlighting rules (⚙ Settings → Highlighting and links).

**One file, one tab.** It is called `file · host`, and it can be renamed
(**✏ Rename…**), moved, pulled out into its own window (**Detach into a
window**) and closed; **Ctrl+Shift+Z** reopens the last one that was closed.
Asking for the same file of the same host again goes to the tab that is
already open instead of opening another. Closing it cuts its connection. The
colored dot says how it is going: green while following, gray once stopped
on purpose, red if it failed.

It has a **text filter** (only the lines containing it are shown, ignoring
case and accents; removing it brings them all back, because nothing is thrown
away), **⏸ Pause** / **▶ Follow** (while paused it stops moving but what
arrives is still kept, and it says how many lines are waiting), the line count
with its cap, **📋 Copy** and **💾 Save…** (to the clipboard or to a file on
this computer, whatever is visible with the filter on), **🗑 Clear** and
**Stay at the end**. **✖ Stop following** (also in the tab's menu) cuts the
reading and leaves what had arrived in sight; **🔄 Reconnect** resumes it
from the end of the file.

A followed file **is kept in workspaces** and reopens on startup if reopening
the last session's tabs is on; it is read again from **the end of the
file**, not from what was on screen. If it was being followed as root, its
tab comes back stopped.

It is read over SFTP from the offset it had reached, **without running any
command on the server**: the path travels as an argument of the protocol and
never pasted into a shell line. If the connection drops it says so right
there, reconnects by itself and **carries on from where it was** (that is what
you lose when you type `tail -F` in a terminal). If what fails is the password
or the key, or you cancel the question, it does not insist: it says so and
waits for **🔄 Reconnect**. One followed as root stops and says so, leaving **▶
Follow as root**. If the server's key has changed when it comes back, it says
so and stops following: **🔄 Reconnect** shows both fingerprints. If the file
is truncated, or disappears and comes back (it has been rotated), it says so
and starts over, the way `tail -F` does.

Setting: ⚙ Settings → **Files and logs** → "Follow files" → *Lines kept for
each followed file* (5000 by default; the oldest are forgotten and it says how
many).

### Comparing two files

Two ways in:

- Right-click a file → **🔍 Compare with the other pane…**. It is compared with
  the file selected in the other pane or, if none is selected, with the one of
  the same name.
- In **Compare…** (folders), picking a file that is on both sides: **🔍 See
  the differences…**.

**A tab** opens (like the follow one: it can be renamed, moved and pulled out
into its own window) and puts them side by side, with each side's line numbers
and the lines marked by color (different, only on the left, only on the right),
and sums up how many there are of each kind. From there you can copy from one
side to the other: **➡/⬅ Copy the whole file…** (leaves the destination with
the same bytes as the source) or, picking a differing line from the list,
**➡/⬅ Copy this block…** (only that stretch, leaving the rest of the
destination written as it was). Before saving, it checks that the file has not
changed on the server since it was read.

Both files are read with the built-in editor's code and its same limits, and
with line endings already normalized: a file with CRLF and another with LF
**do not come out different from top to bottom**; that they are written
differently is said separately.

A comparison is **not kept in workspaces** and does not reopen on startup:
they are two files, each with its own host, and it is a question of the
moment. Saving a workspace says which tabs are left out and why.

### Telling you when a file on the server changes

GodRemote can look at a file on a server every so often and tell you if
someone touches it. There are three ways in:

- in the SFTP browser, right-click the file → **👁 Watch for changes…** (only
  on saved SSH hosts);
- the **🛠 Tools → 👁 Watched files…** menu (with how many there are in
  parentheses);
- the command palette → **Watched files**, which can also be put in the top
  bar (**⚙ Settings → Menu**).

In the **👁 Watched files** window they are added with **➕ Watch another
file…**, and for each one you pick the *Host*, the *File on the server*,
*Look at it every* (from 30 seconds to 24 hours) and *Notify* (in the status
bar, with a system notice, or both). Each row has **▶ Look now**, the pencil
to edit it, the trash can to remove it and a checkbox to pause it without
deleting it.

**The date, the size and the content's SHA-256 sum** are compared, so a change
that leaves the file exactly the same size is noticed too. For files over 4 MB
only the date and the size are looked at, and the window says so. The notice
says which file, of which host, and what changed ("from 20 B to 42 B", "the
content changed"); it also tells you if the file disappears or stops being
readable, and when it comes back.

**🔍 See what changed** opens the compare tab with the previous copy on the
left and the file on the server on the right. For that, GodRemote keeps a copy
of the file (up to 4 MB) in its data folder, readable only by your user; if
there is no copy yet, it says so instead of failing.

It looks **over SFTP only, without running any command on the server**. The
looks run with GodRemote open, even if it is minimized, and if a host asks for
a password that is not in the vault the look **does not wait for anyone**: the
reason is noted and it carries on. If the server rejects the saved password, it
is not sent again on every look, as that could lock the account: it is tried
again when you change it or with **▶ Look now** (the one from KeePass or
Bitwarden, only that way: nothing shows from outside that you have corrected
it). If it went with a one-time code, which may have been used up somewhere
else, it is tried once more before stopping. And if the server does not answer
that it is wrong but closes the connection on receiving it, as it does while
under maintenance, it is tried again on its own about once an hour. When
GodRemote opens, the ones that are due wait until you answer the vault. The
list lives in `vigilados.json`, in the data folder and only for your user: it
is **not synchronized and does not travel in shared folders**, so a folder
someone else shares with you can never slip in a watched path.

### Scheduled folder copies

**🕘 Scheduled copies** opens from the command palette ("Scheduled folder
copies") or under ⚙ Settings → **Files and logs** → "🕘 Scheduled copies…".

**➕ New scheduled copy…** asks for a *Name*, a *Host* (one from the tree), the
*Server folder*, the *Folder on this computer*, the *Direction* (from the
server to this computer, from this computer to the server, or both ways),
*Every* (minutes, with its plain reading: "every day", "every 12 h") and
*What is left over* ("Delete from the destination whatever is no longer in
the source", only in one direction). Each task is switched on and off with
its checkbox, edited (✏), removed (🗑), run by hand with **▶ Run now** and
stopped with **⏹ Cancel**; below you can see when the last pass was and how
it went.

Passes run with GodRemote open, even if it is minimized. Each one opens its own
connection, compares the two folders and copies whatever is needed with the
usual sync plan. As soon as it knows what it is going to copy it says so in the
status bar ("copying N files (X MB)…"), so a big copy does not start unnoticed;
while it runs you see its progress. **Two passes of the same task never
overlap.** If it fails, you are told the same way the status dashboard's
scheduled checks tell you. The connection's questions (a password that is not
in the vault, an unknown server's key) are answered no and counted in the
result ("a password is missing (is the vault locked?)"): **it never waits for
anybody**. If the server rejects the saved password, it is not sent again on
every pass either: as with watched files, it is tried again when you change it
or with **▶ Run now**. When GodRemote opens, the ones that are due wait until
you answer the vault (open it or "Not now").

Local paths belong to each machine, so the tasks are stored with this
computer's settings and are **not synced** with the others.

### FTP and FTPS (full edition only)

- **➕ Session → Protocol: FTP**: **Host**, **Port** (21, or 990 with
  implicit FTPS), **User** or the **Anonymous** checkbox (logs in as
  `anonymous`, without a password) and **Encryption**:
  - **Explicit FTPS (AUTH TLS) — recommended** (the default). If the server
    does not support TLS, it does not carry on in the clear.
  - **Implicit FTPS (port 990)**.
  - **Unencrypted (the password travels in clear text)**.
- **Password**: in the vault, **From KeePass** or **From Bitwarden**, as
  with the other hosts. If there is none, it is asked for when connecting
  and can be saved; if the server rejects it, it is asked for again. With a
  KeePass or Bitwarden entry, **User** can be left empty: the entry's one is
  used (if it has none, it is asked for). The authentication a folder
  defines is the SSH one: an FTP host inherits the user from its folder, not
  the password.
- **Unencrypted**: before the password is sent, **Unencrypted FTP** appears,
  with **Connect unencrypted**, **Cancel** and **Don't warn again for this
  host** (that choice is not published in shared folders). With
  **Anonymous** there is no warning.
- **Certificate**: if a known authority signs it for that name, nothing is
  asked. Otherwise (self-signed, for another name, expired…), you are asked
  as with RDP, with the reason and the fingerprint (**Trust and connect**).
  It is remembered and, if it changes, the connection stops and you are
  asked with both fingerprints (see "When a server's key changes").
- The data channels are encrypted too and resume the control channel's TLS
  session, as vsftpd requires with `require_ssl_reuse`.
- **The browser** is the same as the SFTP one:
  - listing; uploading and downloading whole folders with progress and
    **Cancel**;
  - **Resume** (`REST`/`APPE`);
  - creating folders, renaming and deleting;
  - **🔒 Permissions…** with `SITE CHMOD` (if the server does not support
    it, it is disabled);
  - drag and drop, **Sync…**, **Compare…**, bookmarks and **📝 Edit** with
    this computer's editor;
  - another server (SFTP or FTP) in the left pane and copying between the
    two, also with **🔀 Copy to another server…**.
- **Not available**, because they need SSH: **📝 Edit here**, **💻 Open
  terminal here**, **📜 Follow**, **🔍 Compare with the other pane…**,
  **👁 Watch for changes…**, sudo mode, **Also compare the contents
  (SHA-256)** (it is shown disabled, with its explanation) and following the
  terminal.
- **Passive mode**: `EPSV`, or `PASV` if the server lacks it. Only the port
  is taken from `PASV`: the data channel is always opened to the same
  server. That way there is no "FTP bounce", and servers behind NAT work.
- It works through **SSH jump hosts** (each data channel leaves from the
  last jump host) and through the outbound proxy.
- It opens up to three connections so you can browse while transferring; if
  the server does not allow that many, they take turns.
- **For debugging**: `GODREMOTE_FTP_TRACE=1` writes the commands to standard
  error (never the password).

### Remote file editor

To change a configuration file without depending on an editor on this
computer, GodRemote opens it in a tab of its own:

- **From the SFTP browser**: right-click the file → **📝 Edit here**
  (**📝 Edit** still opens it with this computer's editor).
- **From the command palette**, with an SSH terminal or an SFTP browser as
  the active tab: "Edit a remote file…" asks for the path, full or `~/…`,
  and suggests the folder the terminal is in.
- **The tab** is called "file · host". It uses the connection of the tab it
  was opened from (it opens another SFTP channel over it, without
  authenticating again); if that connection has closed, it opens its own
  with the host's credentials.
- **Editing**: the terminal's font and colors, line numbers and "Ln N,
  col M". Undo and redo with `Ctrl+Z`, `Ctrl+Shift+Z` or `Ctrl+Y`. Tab
  inserts the indentation the file uses (tabs or N spaces, detected; it is
  changed under "Indentation:"), Shift+Tab removes it and Enter keeps the
  line's. With several lines selected, Tab and Shift+Tab indent or unindent
  all of them. A double-click selects a word and a triple-click the line.
  Simple highlighting, chosen by the file name or by its `#!` and changed
  under "Highlighting:": Shell, YAML, JSON, "TOML / INI / conf", "Generic
  (# and //)" and "No highlighting".
- **Large files**: up to 4 MB. Only the visible lines are laid out and
  highlighted: opening, scrolling, typing, selecting everything or undoing
  is just as fast with 4 MB as with a small file (with a 4 MB file, opening
  takes about 30 ms and each keystroke, under 1 ms). Undo stores the
  changes, not copies of the text.
- **Find** (`Ctrl+F` or **🔍 Find**): Enter or F3 goes to the next match and
  Shift+Enter or Shift+F3 to the previous one; it shows "N of M" and has the
  "Match case" checkbox. The "Replace" checkbox adds **Replace** and
  **Replace all**. Esc closes the bar and leaves the match selected.
- **Go to line** (`Ctrl+G` or **Go to line…**): `line[:column]`.
- **Right-click**: **Cut**, **Copy**, **Paste** and **Select all**, with
  their shortcuts, disabling what does not apply (copying without a
  selection, pasting with an empty clipboard). Right-clicking inside the
  selection does not clear it.
- **Save** (`Ctrl+S` or **💾 Save**):
  - It writes a temporary file next to the file, with its owner and
    permissions, and renames it over it. If the server does not allow that
    (a folder without write permission, a server that does not rename), it
    overwrites the file and tells you. A root file is not overwritten: you
    are told and it stays as it was.
  - It keeps the BOM mark, the LF or CRLF line endings (if they are mixed,
    it leaves them alone) and the final line break or its absence.
  - If the file changed on the server since it was loaded (size or date), it
    asks: **Overwrite**, **Reload** (the local changes are lost) or
    **Cancel**.
  - **As root**: from a browser with sudo mode on (see "SFTP: selecting,
    errors and sudo").
- **⟳ Reload** reads the file again and asks first if there are changes.
- **Indicators**: "•" on the tab and "Modified" in the header if there are
  unsaved changes; a red dot if the last save lost the connection.
- **If the connection drops, the text is not lost**: **⟳ Retry** reconnects,
  and **Save a copy on this computer…** writes it to a file only the user
  can read.
- **Closing a tab with changes, or quitting GodRemote**, asks **Save**,
  **Discard** or **Cancel** (**Save all** / **Discard all** if there are
  several). Editor tabs are not reopened on startup.
- **Not opened here**, with a message suggesting **📝 Edit**: files over
  4 MB, binaries (with null bytes), files that are not UTF-8, files with
  lines over 20,000 bytes, folders and special files.

### Importing hosts and backup

**⚙ Settings → Sync and backups → Import hosts or make a backup…**:

- **OpenSSH**: one host for each `Host` in `~/.ssh/config`, with its
  `HostName`, `User`, `Port`, `IdentityFile` and `ProxyJump` (as jump
  hosts).
- **PuTTY**: the `.reg` file produced by
  `reg export HKCU\Software\SimonTatham\PuTTY\Sessions putty.reg`; on
  Windows, also the sessions saved on the computer, directly.
- **MobaXterm**: the file from "Export all sessions to file" or
  `MobaXterm.ini`; SSH, SFTP, Telnet, RDP and VNC are imported, with their
  folders.

What is imported goes into a new folder in the tree. Passwords are not
imported.

The **backup** saves in a single file the hosts, the vault (encrypted, as it
is), the settings, the snippets, the tunnels of the tunnel manager, the
saved views, the workspaces, the themes and, if you want, the keys in
GodRemote's folder.
When it is restored, the current configuration is saved first, in case you
need to go back.

### Syncing the configuration between your computers

![Configuration sync through a replicated folder](docs/sincronizacion.png)

**⚙ Settings → Sync and backups → Sync between my computers…** (also in the palette and, once
it is active, by clicking the 🔄 indicator in the status bar). Choose a
folder you already replicate between your computers (Dropbox, OneDrive,
Syncthing, a network drive, a repository you manage yourself) and a sync
password, the same on all of them.

- The folder holds a single file, `godremote-sync.json`, encrypted with
  Argon2id + XChaCha20-Poly1305 and compressed: nothing can be read, neither
  host names nor users.
- **Synced**: the hosts and folders (with their tags, favorites and SFTP
  bookmarks; of inventory folders, only their definition), the saved views,
  the snippets, the tunnel manager's tunnels, the workspaces, the user's
  themes, the settings and the vault.
- **Not synced**: the private keys and the KeePass databases (only their
  path, as text; if it does not exist on a computer, this is noted under
  "Latest notices" and connecting gives the usual error), the logs, the
  recordings, the command history, the recent list, the accepted TLS
  fingerprints and the settings specific to each machine (editor, local
  shell, session logging, proxy, network profile in use, X server, tunnelled
  browser, SSH agent and its path, `bw` tool, RDP keyboard, local SFTP
  bookmarks, scheduled copies, title bar, presentation mode, unlocking the
  vault with the system and whether new versions are installed on their
  own).
- **When**: on startup (as soon as there is a password), a few seconds after
  something changes here or in the folder, every so often (5 minutes by
  default) and with **🔄 Sync now**. Also with the window minimized.
- **How it merges**: three-way, item by item and field by field, with the
  last agreed state as the base. If only one side changed, that side wins;
  two changes in different fields of the same host are both kept; deletions
  propagate and do not come back to life. No timestamp decides anything, so
  clocks that are out of step do not matter.
- **Conflicts**: if both sides changed the same thing differently (or one
  deleted what the other changed), you are asked: **Mine** or **The
  folder's**, one by one or all at once. Until you choose, each side keeps
  its own.
- **Pre-sync backup**: before changes that came from outside are applied on
  this computer, `antes-de-sincronizar-….json` is saved in GodRemote's
  folder (the last 10). They are restored from "Import and backups".
- **The vault** travels as a single block, encrypted with its master
  password: sync never sees a secret. If it changed on one side only, the
  other side receives it. If it changed on both, with the vault open they
  are combined secret by secret (and you are asked about the ones that
  clash); with the vault closed it stays as a conflict until you open it or
  keep one of them whole. If the one in the folder has a different master
  password, it is asked for in order to combine them.
- **The sync password** is stored in the vault; with the vault closed it
  lives only in memory and is asked for.
- **If something goes wrong**: with a half-written file or the folder not
  mounted it retries by itself, without touching anything; with the wrong
  password or a damaged file it says so clearly, without touching anything;
  if two computers write at the same time, the one that loses notices and
  sends its own changes again; and you are told about any "conflicted" copies
  left by the sync service, and they can be deleted. If the damaged file is
  one of this computer's, it does not sync and says which one; once it has
  been set aside, what it held does not count as deleted: the other computers
  keep it and it comes back here from the folder.
- **You can update them one at a time**: a computer with an earlier version
  does not show what it does not know yet, but leaves it in the folder, and
  gets it when it is updated.
- **Changing the password or repairing a damaged file**: type the new one
  and press **Rewrite the folder with what this computer has…**; on the other
  computers, type the new one.

### Sharing a folder of hosts with teammates

**⚙ Settings → Sync and backups → Folders shared with teammates…** (or the palette).

- **Publish**: choose one of your folders, the destination file (in a
  location your teammates can reach) and a shared password. Its hosts and
  subfolders are published with address, user, key path, jump hosts, notes,
  colors, tags and SFTP bookmarks. **Not published**: passwords or anything
  from the vault, commands on connect, tunnels, agent or X11 forwarding,
  TOTP autofill, "bypass the proxy", favorites, the tmux option, the
  permission for old SSH algorithms, the KeePass, Bitwarden or saved vault
  credential reference, "Don't warn again" for unencrypted FTP, inventory
  folders, or serial-port hosts. It is published again with **Publish now**
  or by itself when the folder changes, and it never overwrites a file that
  is not an earlier publication of its own.
- **Subscribe**: file path and password. The folder appears in the tree as
  "👥 Name (shared)", read-only: you can connect (also to all of them at
  once), open SFTP, read their notes (**📃 View notes**), run commands on its
  hosts and duplicate a host (the copy goes outside the folder and is now
  yours), but not edit, move, delete or create anything inside it. With **My
  user** and **My authentication** (private key or agent) you use your own
  on its SSH hosts without touching what is published. It updates itself (it
  is checked every 30 seconds); with no connection the last copy is used.
  **Unfollow…** removes its hosts or leaves them as a folder of your own.
- If a shared host disappears, its open tabs keep working (you are told),
  but they are not saved to be reopened on startup. If its address, port or
  protocol is changed, you are told and the password you had saved for it is
  forgotten.
- The folders you follow are not included in your sync. If you follow the
  same one from two of your computers, the saved credentials are valid on
  both.
- The passwords of shared folders are stored in the vault; with the vault
  closed they are asked for.

### Language

The interface is in Spanish and in English. By default it uses the operating
system's language (Spanish if the system is in Spanish, Catalan, Galician,
Basque or Asturian; English in any other case) and it is changed in
**⚙ Settings → General → Language**, instantly and without restarting. The names of
the built-in themes, the configuration files and whatever is already written
in a terminal or in a log do not change with the language.

### New version notice and About

At most once a day, on startup and also while GodRemote is open,
`github.com` is asked what the latest published version is. If there is a
newer one, GodRemote downloads it and installs it when you close it (see
[Updating itself](#updating-itself)). If that part is turned off, or your
copy cannot update itself, the status bar says "⬆ Version X available".

- If the query fails, it is retried after 15 minutes, after an hour and then
  every 6 hours. When coming back from sleep, if a query was due, it is made
  a minute later.
- While the program is open, `version.json` is read again every minute: if
  another instance (for example, the portable one and the installed one,
  which share the data folder) has already seen a new version, this one shows
  the notice too. The version seen only goes down if a query made more than
  ten minutes later no longer finds it: it has been withdrawn.
- The github.com certificate is checked against Mozilla's authorities and
  also against the system's (the Windows store, the macOS keychain,
  `/etc/ssl` on Linux): that way it works behind a company proxy that
  inspects HTTPS.

In **⚙ Settings → General → Updates**, next to **Notify when a new version is
available**, there are the **Check now** button (it asks right away, also
with the notice turned off) and a status line. For example:

- "Last check: today at 10:32 — you have the latest version (0.10.1)";
- "A new version is available: 0.11.0 (you have 0.10.1)";
- "Could not check: invalid certificate: issued by an unknown authority (a
  company proxy inspecting HTTPS?)".

Below come the technical detail, the time of the last attempt and that of
the next one.

**⚙ Settings → About** (or "ℹ About" in the palette, which opens the
settings at that category) shows the icon, the
version, the edition and the SSH library, the author, the license
(GPL-3.0-or-later) and the links to the project page and to the downloads.
**✨ What's new in this version** opens the news tab. The **Check for
updates** button asks on the spot; the result appears right there and also
updates `version.json` and the status bar.

The "hardened SSH" edition does not make this query, nor does it download
anything. In the settings and in "About" it explains so in one sentence with
a link to the downloads; there, the **Check for updates** button opens that
page in the browser.

### Updating itself

When the notice finds a new version, GodRemote downloads it in the
background, checks it and leaves it ready. **It never closes or restarts on
its own**, because that would cut your sessions: the new version is
installed when you close GodRemote. This is part of the full edition.

The status bar says how it is going ("Downloading 0.17.0… 43%", "⬆ Version
0.17.0 ready"), and the download also appears in the [activity
panel](#activity-panel), where it can be stopped: no window downloads it again
on its own until GodRemote is opened again. Clicking the notice opens the
**New version** window:

- **Update and reopen** closes GodRemote, with the usual questions if there
  are open sessions or unsaved files, installs the new version and opens it
  again with the tabs you had, even if reopening them on startup is turned
  off. Tabs of connections that are not saved, containers, comparisons and
  files open in the editor do not come back.
- **See the changes** opens that version's page in the browser.
- **Skip this version** means that no window mentions it again until there is
  another one. You can change your mind in the settings with **Offer it
  again**.

It uses the same package your copy came from:

| Your copy | How it is updated |
|-----------|-------------------|
| Windows installer | With the new installer, when the last GodRemote window is closed. |
| `.zip` on Windows, `.tar.gz` on Linux and macOS | The executable is replaced where it is. It must still be called `GodRemote`, and its folder must be writable. |
| macOS application | It is replaced as a whole by the one in the new disk image. If that is not possible (for example, because you opened it from the image itself), the image is left downloaded and the window offers to open it so that you can drag it to Applications. |
| `.deb` package | It is downloaded on its own, but installing it needs administrator permissions: **Open a terminal** leaves the `sudo apt install …` command typed in, for you to read and press Enter. |
| Compiled by you | It only tells you. |

**What is checked.** Each version is published with a signed file that says
which packages it has, their size and their SHA-256 checksum. GodRemote
carries the public key of whoever publishes it, and without that signature
it uses nothing of what it receives. It then checks that the version is
later than yours and that the package has the size and checksum the file
states, when it is downloaded and again right before it is installed. With the
`.deb` and the disk image, that second check is made when you press the
button. It only downloads over HTTPS from `github.com` and
`githubusercontent.com`.

**If something goes wrong, you stay as you were.** Before the program is
replaced, GodRemote checks that the new one works on your computer, and the
previous one is kept next to it until the new one has been open for a few
seconds. If the new one cannot be opened after **Update and reopen**, or
closes as soon as it opens, the previous one comes back and the window says
why, only once. GodRemote does not try more than twice on its own: from then
on it is up to you, with **Try again**. (With the Windows installer, the
installer makes the change; if it does not finish, that is told too.)

Also:

- If the download fails, it is retried after 15 minutes, after an hour and
  then every 6 hours.
- A version that has just been created takes a while to get its packages.
  Meanwhile you see "⬆ Version 0.17.0, being published" and it is checked
  again every 15 minutes.
- With several GodRemote windows open, only one downloads it. If one
  installs it on closing, the others say so and go on with the version they
  had. Skipping it or stopping the download in one holds for all of them. On
  closing, the setting is looked at again: if it has been turned off in
  another one, nothing you have not asked for is installed.

**⚙ Settings → General → Updates** has two checkboxes. With **Download and
install it automatically** turned off, GodRemote only tells you, and
downloads it if you ask with **Download and update**; it belongs to each
computer and is not synced. With **Notify when a new version is available**
turned off, it does neither on its own. If your copy cannot update itself,
the reason is explained right there.

### What's new in each version

The first time you open a version, a tab comes up, **✨ What's new**, with
what it brings: in groups, one or two sentences per improvement and where
everything is. It waits until you answer the vault and last time's tabs are
reopened, and stays in front. If you opened GodRemote for something else (a
host on the command line, a link or a workspace), it comes up behind, with
its dot in color until you look at it.

- It is a tab like the others: you can move it, take it to its own window
  and close it, and closing it takes you back to the one it covered. It is
  not reopened on startup, it is not kept in workspaces and `Ctrl+Shift+Z`
  does not bring it back.
- If you skipped versions, the news of every one you missed is there: the
  newest open and the earlier ones folded below.
- To see it again: **⚙ Settings → About → ✨ What's new in this version**, or
  "What's new" in the command palette. The command can also go in the top
  bar.
- The text is inside the program, in the interface language: nothing is
  downloaded. At the end there is a link to the full list of changes, on
  GitHub.
- The "hardened SSH" edition does not show what only the full one has.
- It does not come up on a new installation. The last version whose news you
  have seen is kept in `novedades.json`, in the data folder.

### Desktop notifications

GodRemote already tells you in its status bar what is going on, but you only
see that with the window in front of you. With **desktop notifications** the
desktop shows a notification even if GodRemote is minimized or behind another
window.

They are configured under **⚙ Settings → General → System notices**:

- **Also notify outside the window, through the desktop** (on by default).
- **Only when the GodRemote window is not in front** (on by default): while
  you are in front of it, the status bar already tells you.
- **Notify about:** *When a long command finishes*, *When a trigger fires*,
  *When a check, a scheduled copy or a watched file has something to report*,
  *When a file transfer finishes* and *When a connection is lost*. Each one
  is switched on separately; the one for checks also covers the status
  dashboard's other alerts.
- **🔔 Try the notice**: shows a sample notification so you can see how this
  desktop paints it.

The notification carries the name (of the tab, the host, the watched file or
the scheduled copy) and what happened, and nothing else. **Clicking it
brings GodRemote to the front and opens the tab that caused it**, if there
is one. Ten identical notifications in a row are one (the same text is not
repeated within a minute) and at most five go out per minute: a burst does
not fill the desktop.

On Linux the desktop is used over D-Bus with whichever tool is there:
`notify-send` (package `libnotify-bin`), which can also tell whether you
clicked the notification, and otherwise `gdbus` (it comes with GLib), which at
least shows it. If neither is there, or there is no desktop session, GodRemote
stays quiet and says so in the settings. On Windows the notification-area
balloon is used, which Windows 10 and 11 show as a notification and keep in
the action center. On macOS `osascript` is used.

### Christmas and New Year greeting

During these holidays, the first time you open it each day, GodRemote greets
you in its own way, with a full-window animation that lasts about 11
seconds:

- **From December 20 to 31, 2026** it logs in to the North Pole over SSH and
  compiles a Christmas tree made of code, while ones and zeros fall like
  snow.
- **From January 1 to 9, 2027** the year goes from `11111101010` to
  `11111101011`, and rockets burst into characters.

Any key or a click takes it away. Whatever you press to dismiss it does not
reach the terminal or anything else behind it, which keeps working in the
meantime. At the bottom, **Don't show again** turns it off for good, both
the Christmas one and the New Year one. While the dates last you can watch
it again from the command palette (`Ctrl+Shift+P` → "Show the Christmas
greeting" or "Show the New Year greeting").

It does not come up if you open GodRemote with a target (a link or the
command line), in presentation mode, or if you are already typing; with the
window minimized, it waits until it is visible. If a connection asks you
something, it goes away at once. It does not come back in later years, has
no sound and does not connect to anything.

### Crash reports

If GodRemote closes by itself —or a background task of its own crashes without
taking the application down— it leaves a report in `informes/` in the data
directory with the date, the version and the edition, the system, the thread,
the message and the place of the crash, and the backtrace if there is one.
**It is not sent anywhere**: it stays on your computer.

When you open it again, if there are new reports, the status bar says so with
a discreet notice —**⚠ GodRemote failed last time**— that opens the **Crash
reports** window, with **📋 Copy**, **🗑 Delete**, **🗑 Delete all** and a
button to open the folder; the cross next to it clears the notice without
opening anything. They are also under **⚙ Settings → General → Crash
reports**.

The report carries only what is needed: the message is trimmed to 500
characters, the backtrace to 80 lines, the whole report to 16 KiB, and
personal paths are replaced (`~`, `<datos>`). The program's state is not
dumped, and nothing from the vault. The **10** most recent reports are kept,
and at most 3 per session (so a background task failing in a loop does not
fill the folder). In released versions the backtrace may carry only
addresses: the executable ships without symbols.

### Snippets and shortcuts

A snippet is a named text or series of commands that is sent to the active
terminal. **⚡ Snippets** lists them (with their shortcut next to them) and
lets you:

- **New snippet…**: name, text and shortcut. Each line break is Enter; if
  the text does not end with a line break, it is left typed, waiting for you
  to complete it. `\e`, `\t` or `\x03` stand for special keys.
- **Record by typing in the active terminal**: what you type until you press
  **Stop** is saved as a snippet.
- **Manage snippets and shortcuts…**: edit, launch and delete.

To assign a shortcut, press **Assign…** and then the key combination. Any
combination with Ctrl or Alt is valid, and so are the function keys
(F1–F12), alone or with Shift, also with the right-hand Ctrl (see "Command
palette and shortcuts"); a single letter is not valid, nor are Ctrl+C,
Ctrl+V and Ctrl+X or the combinations of an action in **⚙ Settings →
Keyboard and mouse**, and two snippets cannot share a shortcut. Shortcuts act
when the keyboard is in a connected terminal, and take priority over
whatever that combination means in the shell (which is why Ctrl+Alt+letter,
Ctrl+Shift+letter or the function keys are the best choice: they do not
clash with anything).

The text can use **variables**, which are replaced when it is launched:
`{{host}}`, `{{user}}`, `{{port}}`, `{{name}}`, `{{date}}` and
`{{time}}`. With `{{?Service}}` or `{{?Service=nginx}}` you are asked for a
value (with its default) before it is sent. With broadcast on, each terminal
receives the snippet with its own data. Anything between double braces that
is not a variable (`docker ps --format '{{.Names}}'`) is left as it is.

### Typing in several terminals at once

The **📡 Broadcast** button in each terminal's header opens its options:

- **Type in several terminals at once** turns it on.
- **In all open terminals**, or **only in the ones I choose**, checking them
  in the list.

With broadcast on, what you type, paste or launch with a snippet in one
terminal of the group is also sent to the others: you type `hello` and it
appears in all of them. While you are typing for several, the terminal has a
colored frame, the header says how many you are typing in and their tabs
change color. A terminal that is not in the group keeps working separately.
Broadcast turns itself off when the application is closed. **🔌 Connect to
all** can turn it on for you with the hosts in a folder, once they have
finished connecting.

## Where the data is stored

In the user's configuration directory (`~/.config/godremote` on Linux,
`%APPDATA%\godremote` on Windows; it can be changed with the
`GODREMOTE_HOME` variable):

| File | Contents |
|------|----------|
| `sessions.json` | Tree of hosts, with their tags, favorites, colors, SFTP bookmarks and references to KeePass, to Bitwarden and to the saved vault credentials, and the definition of the inventory folders. **Contains no secrets.** |
| `vault.json` | Passwords, passphrases, TOTP secrets and saved credentials (name, user and password), encrypted (also the KeePass master passwords you choose to save). |
| `vault-unlock.dpapi` | Only on Windows, with "Unlock the vault with this computer": the master password, encrypted with DPAPI. On Linux and macOS it goes in the system keyring. |
| `keys/` | Keys generated or imported from the application. |
| `themes/` | The user's themes. |
| `settings.json` | Chosen theme and the other settings, including the keyboard shortcuts (`teclado`), the keepalive, the triggers, those of the status dashboard and its scheduled checks (`panel_estado`) and the local SFTP bookmarks (`marcadores_locales`). |
| `vistas.json` | Saved views of the tree. Synced and included in the backup. |
| `espacios.json` | Workspaces: the tabs, split view, tunnels and dashboard of each one (identifiers, names and paths; no secrets). Synced and included in the backup. |
| `recientes.json` | Recent connections and the collapsed sections above the tree. It belongs to this computer: not synced or included in the backup. |
| `inventarios.json` | State of the inventory folders on this computer (last update, last error, stopped machines). Not synced or included in the backup. |
| `instancia.sock` | Only while a window is open, on Linux and macOS: the channel through which another invocation hands it its targets (if the path is too long, it goes in `$XDG_RUNTIME_DIR`). On Windows, `instancia` holds the name of the pipe. |
| `state.json` | Tabs open on exit (to reopen them, with their tmux session if they had one and, in the file browser, the left pane's host and the folders). |
| `version.json` | When it last checked successfully whether there is a new version, the highest published version seen and, if the last query failed, when, how many times in a row and a code for the reason (no data of yours). Instances that use the same folder share it. |
| `actualizaciones/` | The downloaded new version, with its signed file, until it is installed, and how the last attempt of each copy of GodRemote went. Between "Update and reopen" and the next start it also holds the tabs you had. Not synced or included in the backup. |
| `novedades.json` | The highest version whose news you have already seen: that is why the tab comes up only once with each version. It belongs to this computer: it is not synced and is not included in the backup. |
| `ventanas.json` | Position and size of the last detached window of each host and tab type. It belongs to this computer: it is not synced and is not included in the backup. |
| `ventana-principal.json` | Size and position of the main window, whether it was maximized, the width of the tree and the collapsed folders. It belongs to this computer: it is not synced and is not included in the backup. (`ventana-principal.lock`, empty, is only used to know whether another window is already open.) |
| `felicitacion.json` | The last day the Christmas or New Year greeting came up (`ultima`) and whether "Don't show again" was pressed (`no_volver`). It belongs to this computer: it is not synced and is not included in the backup. |
| `logs/` | Terminal session logs and `.cast` recordings. |
| `command_history.json` | Command history per host. Not included in the backup. |
| `edit/` | Temporary copies of the remote files opened with this computer's editor (**📝 Edit**). Those closed with changes not uploaded stay here until you delete them. For your user only. |
| `macros.json` | Snippets and their shortcuts. |
| `tunnels.json` | The tunnel manager's tunnels, with which one is the status bar's favorite (`favorito`). |
| `navegador/` | One tunnelled-browser profile per host (`navegador/<id>/`), created for your user only. It holds that server's cookies and sessions. It is not synced and is not in the backup; it is deleted from the settings or from the host's settings. The one of a temporary connection goes in `navegador/temporal-<id>/`, with an empty `.lock` next to it while it is in use, and is deleted by itself. |
| `sync.json` | Folder, interval and name of this computer for sync. |
| `sync-estado.json` | The last state agreed with the sync folder (the base for the merge) and the pending conflicts. |
| `antes-de-sincronizar-*.json` | Backups taken before applying synced changes (the last 10). |
| `shares.json` | Folders I publish and folders I follow, with the last copy of the latter. |
| `tls_known_hosts.json` | Fingerprints of the accepted RDP and FTPS certificates. |
| `rdp/` | Logs of the last run of the external RDP client. Those of a temporary connection are deleted when the client closes. |
| `vigilados.json` | Files on servers that are being watched: host, path, how often it is looked at, how to tell you, and the last thing seen of each one (date, size and sum). Saved for your user only. It is not synced and does not travel in shared folders, because it belongs to this computer. |
| `vigilados/` | The last known copy of each watched file (up to 4 MB), so what changed can be shown. For your user only; not synced and not in the backup. |
| `informes/` | Reports of the times GodRemote closed by itself (date, version, system and the crash's backtrace; personal paths are replaced). The last 10. It is not synced, does not go into the backup, and is not sent anywhere. `vistos.json` records which one you saw last. |

**If a data file is damaged** (or comes from a newer version and is not
understood), GodRemote starts without it and tells you once, with its name. It
leaves the file alone until there is something to save: then it sets it aside
as `<name>.danado-<date>-<time>.json` (for example,
`sessions.danado-20261224-134630.json`), never over another copy, and writes
the new one. If it cannot be set aside, it is not written over. If only some
items are wrong, it loads the rest and does the same. A `vault.json` that is
not understood is never replaced by a new one.

The keys of SSH servers are not here but in `~/.ssh/known_hosts`, shared
with the system's `ssh` (`known_hosts.old` is the copy from before the last
replacement).

If the master password is forgotten, the secrets in the vault cannot be
recovered; the rest of the configuration remains intact.

## Security

- **The only connections GodRemote makes without being asked** are to keep
  itself up to date, and always to GitHub. At most once a day (on startup or
  while the program is open; if it fails, it is retried after 15 minutes,
  after an hour and then every 6 hours) it makes an HTTPS request to
  `github.com`, with no body or user data, and reads from the response the
  number of the latest published version. If it is newer, it downloads it
  from `github.com` and `githubusercontent.com` and installs it when you
  close GodRemote. Everything goes through the outbound proxy, if there is
  one.
  - Nothing that is downloaded is used without checking the signature
    (Ed25519) of whoever publishes GodRemote against the public key inside
    the executable. The signature covers the version, and the size and
    SHA-256 checksum of each package, and it is checked again right before
    installing: controlling the network, a certificate or the downloads page
    is not enough to slip a program in. A version equal to or older than
    yours is not accepted either.
  - The server's certificate is checked against the Mozilla authorities the
    program ships with and against the system's (so that it works behind a
    company proxy that inspects HTTPS); only the query and the download of
    versions use the system's.
  - The notice and the download are turned off separately in **⚙ Settings →
    General → Updates**. The "hardened SSH" edition has none of this: it
    does not include TLS and makes no connection on its own.
- **Telnet, VNC and unencrypted FTP encrypt nothing**: use them only on
  trusted networks or through an SSH tunnel.
- **Typing the password** of a host only happens when you choose it in the
  menu, never on its own. It is not shown, it does not appear in any log or
  trace, and it is wiped from memory when it finishes. It goes wherever the
  cursor is on the remote host: check first that it is the password field.
  Over VNC it travels unencrypted, like everything else.
- **FTP**: with "Unencrypted", the password and the files travel in the
  clear; before the password is sent you are warned (except with "Don't warn
  again for this host" or with "Anonymous"). With explicit FTPS, if the
  server does not support TLS it does not carry on in the clear. The
  certificate is checked against the Mozilla authorities the program ships
  with; if it does not pass, you are asked with its fingerprint, and if it
  changes the connection stops and you are asked with both. The data
  channels must present the same certificate as the control channel. Only
  the port is taken from the `PASV` reply: the data channel never goes to an
  address the server gives. A name with line breaks cannot sneak in another
  command.
- **Old SSH algorithms**: not used by default. With a host that has them
  allowed they are offered last, and while they are in use the tab says so.
  Someone with resources who is on the network could decrypt that connection
  or impersonate the host: allow them only where there is nothing else.
- With the external RDP client the password is passed through standard input
  (FreeRDP 2 and 3), never on the command line.
- Dynamic and local tunnels listen on `127.0.0.1` unless another address is
  given.
- X11 forwarding gives remote applications access to the X server (they can
  read the keyboard and the screen of the other X applications): enable it
  only with trusted servers. With the built-in server that access stays
  among the X applications of that same tab (also when they appear in
  separate windows): it does not reach the rest of your desktop.
- **Agent forwarding**: for as long as the session lasts, whoever
  administers the remote host can use your keys through the agent (not copy
  them). Enable it only on trusted hosts. Agent channels opened by a server
  that was not asked to forward the agent are rejected.
- **Outbound proxy**: the proxy sees which hosts and ports you connect to
  (not the content, which is encrypted in SSH, RDP and FTPS; in Telnet, VNC
  and unencrypted FTP it would see it). With an HTTP proxy the user and the
  password travel unencrypted as far as the proxy.
- **Tunnelled browser**: its SOCKS5 proxy listens on `127.0.0.1` only, on a
  random port and only while the browser is open. Chromium does not support
  a username and password for SOCKS5, so meanwhile any program on your own
  computer that guesses the port could use the tunnel: the same risk as an
  `ssh -D` by hand. Each host's profile lives in GodRemote's data folder,
  created for your user only (`0700` permissions on Linux and macOS), and
  holds that server's cookies and sessions; it can be deleted. The separate
  profile is not a nicety: without it, an already-open browser would keep
  only the address and drop the flags, proxy included, and the traffic would
  go outside the tunnel. `--disable-web-security`,
  `--ignore-certificate-errors` and `--remote-debugging-port` are never
  passed. A host's start page does not travel in shared folders: it is
  removed when publishing and when receiving, because it would make
  GodRemote open an address set by someone else.
- The built-in X server only serves connections that arrive through an SSH
  forwarding and present that session's cookie. If you enable "Also accept
  programs from this computer", it also listens on `127.0.0.1` **without
  authentication**: any program on your computer can connect.
- The links in the terminal are written by the server: only those starting
  with `http`, `https` or `ftp` are opened, and they are handed to the
  browser without going through a command interpreter. An address written as
  such is the one that opens; in links with their own text (OSC 8) the
  server chooses the text, and on hover you see the real address. If the
  text looks like another address, or the address has a user name before the
  host, you are asked before it opens.
- **Clipboard from the server (OSC 52)**: the server can write to the
  clipboard, never read it: read requests are not answered. More than 1 MiB
  is discarded, and replaying a recording copies nothing. What the server
  copies is what you will paste next: with servers you do not trust, choose
  "Ask" or "Don't allow".
- **Images in the terminal**: what comes from the server is bounded before
  any memory is reserved (size of each sequence, pixels and dimensions
  announced by the headers, decompression, number of images and memory per
  terminal) and decoded off the interface thread. The server can never make
  GodRemote read a file or memory on this computer (the kitty protocol
  allows it, and it is refused) or save anything to disk (an iTerm2 file to
  download is ignored).
- A tunnel in the manager set to start automatically opens an SSH connection
  every time you start GodRemote: set it only on trusted hosts.
- **Second factor (TOTP)**: the secret is stored encrypted in the vault,
  never in the clear, and the same code is not sent twice.
- **Triggers that send text**: they answer any server or program that writes
  that text. Do not put passwords in them: they are stored unencrypted in
  `settings.json`.
- **Logs, recordings and command history**: they keep what was seen on
  screen, including secrets typed in plain view (`mysql -pclave`). On Linux
  and macOS they are created readable only by the user (permissions 0600).
- The command history is read from the screen, which is written by the
  server: that is why the normal action is to type the command in the
  terminal without running it.
- A `.cast` from someone else is untrusted input: when it is opened, its
  size, its dimensions and its timings are bounded, and whatever it asks the
  terminal is not answered.
- **Sync and shared folders**: what comes from the sync folder or from a
  shared file is treated as untrusted input even if it decrypts: limits on
  size, number of items and depth, bounded key-derivation costs, and only
  the usual configuration files are written.
- From a shared folder, nothing is accepted that would make GodRemote act on
  someone else's behalf (commands on connect, tunnels, forwardings, the tmux
  option, the KeePass, Bitwarden or vault credential reference, "Don't warn
  again" for unencrypted FTP, inventory definitions) or lower the security
  of your connections (the permission for old SSH algorithms), nor line
  breaks in single-line texts. The identifiers of its hosts are derived:
  whoever publishes cannot make them match those of your hosts in order to
  take their credentials. A saved password always belongs to a host, never
  to the folder, and a file older than the last one seen is not accepted.
- Anyone who has the password of a shared folder and can write to its path
  can replace what is published: give it only to those who should publish or
  read.
- `sync-estado.json`, `shares.json` and the pre-sync backups hold
  configuration in the clear (like `sessions.json`), with private
  permissions; the vault is always encrypted inside them.
- **`ssh://` links and the command line**: a link is treated as hostile
  input and nothing it carries is ever run. The host can only be an ASCII
  name or an IP address: nothing starting with "-", no spaces, no invisible
  or control characters. The system passes links as `--enlace URL`, and only
  one argument is accepted after that marker: that way quotes slipped into
  the address cannot sneak in `--open …` and skip the confirmation. The
  channel between windows is local and the user's own (socket 0600, or a
  pipe that does not accept remote clients), and the receiver parses the
  arguments again as if they were its own.
- **tmux**: the session names that come from the server are checked against
  an allow list (unaccented letters, digits, `_`, `-`, `.`, at most 64
  characters). Those that do not pass are shown sanitized and cannot be
  chosen, and nothing unchecked goes into a command.
- **Containers**: what the server answers never goes into a command as is.
  Actions use the container's hexadecimal ID, Kubernetes names must follow
  its rules, every argument is quoted and rejected if it contains `$`,
  quotes, slashes or control characters; whatever does not pass is shown
  sanitized and "(no actions)". Lists and output are capped and every
  command has its time limit. Only the host you already reach is asked: no
  containers are searched for on the network. "Use sudo" is neither
  published nor accepted in shared folders.
- **Inventory folders**: nothing from the inventory is ever run. The
  commands that are run are always the same, with the options as separate
  arguments. What they return is bounded: single-line texts, addresses with
  address characters only, at most 5,000 hosts, 32 MiB of output and 2
  minutes per command. A jump host is only taken if
  `ansible_ssh_common_args` is exactly `-o ProxyJump=host` or `-J host` and
  that host is in the inventory.
- **KeePass**: GodRemote only reads the database, it never writes it. The
  file is bounded (64 MiB) and a database that asks for an excessive key
  derivation cost is not opened. The master password is remembered in memory
  while GodRemote stays open and the vault does not lock; it is only saved
  in the vault if you ask for it.
- **Bitwarden**: GodRemote only reads, with the official `bw` tool, and does
  not use `bw serve` (it opens a local API without authentication). The
  master password is never saved: it goes to `bw unlock` in an environment
  variable that only that process has, never on the command line or on
  disk. The session key it returns lives in GodRemote's memory (it is zeroed
  when released) and travels to the following calls in `BW_SESSION`, only in
  the child process's environment. Bitwarden is locked again (`bw lock`)
  with the GodRemote vault, after inactivity and on closing. What `bw`
  answers is bounded as untrusted input (size, nesting, length of the
  texts). The copies left in memory without being wiped are listed under
  "Known limitations".
- **Unlocking the vault with this computer** trades security for
  convenience: whoever can use your session on this computer will be able to
  open the vault. On Linux it is protected by the desktop keyring; on
  Windows, Windows Hello is only a gate, and a program running under your
  account could decrypt what is stored with DPAPI. It is off by default and
  belongs to each machine.
- **Files through the RDP clipboard**: the names that come from the server
  are sanitized (no paths or "..", no characters that are not valid on
  Windows, no reserved names such as `CON` or `NUL`, bounded length,
  duplicates renamed). The number of entries and the size are bounded, no
  more data than announced is ever written, nothing leaves the chosen folder
  (links are not followed) and nothing is overwritten without asking.
- **Copying between servers** (SFTP and FTP): the names that come from the
  source cannot leave the destination folder (`..`, backslashes, names that
  are not UTF-8), and nothing is written through symbolic links in the
  destination.
- **Saved vault credentials**: the name, the user and the password are
  encrypted in the vault; the host's settings only store the identifier.
  Shared folders never carry that reference, neither when publishing nor
  when receiving: whoever publishes cannot make your hosts use one of your
  credentials with another server. Reusing another host's password never
  shows it, and turning it into a credential deletes the host's own copy
  only after saving the tree that points to the credential.
- **Server info bar per host**: the disk paths go inside a command that runs
  on the server, so each host's or folder's paths are validated (only
  absolute paths with harmless characters) when typed, when loading, when
  syncing and when publishing or receiving a shared folder.
- **Detail panels of the info bar**: the commands run on the server are
  always the same, without `sudo` and with bounded output, and only while
  the panel is open. What they return is treated as untrusted input: lists
  and texts are trimmed, control characters and those that reverse the
  writing direction are removed, and impossible numbers (negative, infinite,
  counters that go backwards) are discarded.
- **Scheduled checks**: they are your own commands that run by themselves,
  periodically, on all the hosts in the chosen folder. They travel with
  sync, but they are never published or accepted through shared folders.
- **Connection diagnostics**: the report never carries passwords, keys,
  passphrases, codes or anything from the vault. "Hide names and addresses"
  comes checked, but it is heuristic (see "Known limitations"): go over the
  report before sharing it. Without "Test authentication too" no credential
  is sent, only the user. Only the address and port of the host and of its
  jump hosts are tested: it does not scan ports or networks.

## Known limitations

- **Built-in RDP**: tested end to end against FreeRDP 3's "shadow" server:
  NLA and TLS only, certificate, passwords, mouse and keyboard, through an
  SSH jump host and sound negotiation. Live resizing, files through the
  clipboard and sound decoding are also tested against synthetic servers
  (IronRDP's server ends), because "shadow" does not resize, has no
  clipboard and emits no sound. Against Windows (the Remote Desktop of the
  CI's Windows Server), an automated test covers NLA, certificate, desktop,
  mouse and keyboard, wrong password, live resizing, a session with sound
  and a clean close; as extra checks, which only warn if they fail, it also
  tries the text clipboard, non-ASCII text, files in both directions (with
  five upload rounds: from 0 B to 20 MiB, with ñ and spaces, up to twenty
  files in a row), that the sound arrives, the Spanish keyboard, **Type**
  with accents, ñ and €, and that Ctrl+Alt+Del opens the security screen.
  Untested against xrdp and GNOME Remote Desktop. Network Level
  Authentication (NLA) with NTLM, no Kerberos. No RD Gateway, farm
  redirection or smart cards; no microphone, drives, printers or multiple
  monitors. Files: up to 10,000 entries and 1 TiB per copy; those over 2 GiB
  only if the server supports large files; paths longer than 259 characters
  and links inside folders are not offered. What is copied on the remote
  host cannot be pasted directly into an application on this computer: it is
  saved with the button. Sound: through the static RDPSND channel or the
  dynamic audio channels (no UDP), in PCM, G.711 or ADPCM, with about 120 ms
  of delay; on Windows Server, sound redirection is disabled by default and
  has to be allowed on the server; on Linux, the full edition needs the ALSA
  library (`libasound2`). If something fails, the same session can be opened
  with the external client (right-click → "Open with the external client").
  The first run against Windows showed that Windows drops keystrokes when
  too many arrive at once (text sent in one go now travels at about 650
  characters per second), that `Ctrl+V` could paste the previous content,
  and that after resizing it was worth asking for the whole desktop to be
  repainted. All three are fixed, and with them the CI test also verifies
  against Windows non-ASCII text, keyboard bursts, the clipboard in both
  directions, files in both directions, the full repaint after resizing and
  sound (a tone that arrives and is decoded).
- **Built-in RDP keyboard**:
  - The tables were written from the Windows layouts. When in doubt, a
    symbol goes as Unicode.
  - Only the Spanish one has been tested end to end (against the "shadow"
    server's X display); against Windows the CI test checks it as an extra.
    The others, only with unit tests.
  - The remote host must use the announced layout. If its session has
    another one, the symbols come out wrong; it is fixed by choosing it in
    the host's settings.
  - What goes as Unicode is not injected by servers that do not support it
    (old xrdp).
  - Detection on macOS, GNOME, KDE and Wayland has not been tried live, only
    their parsers. The external client uses its own layout.
  - `Ctrl+V` with no local text is recognized when the V is released: if
    Ctrl is released first, it is lost.
  - `Ctrl+Alt+End` only has a unit test: it has not been tried in a real
    session.
- **Built-in RDP files**: what is copied in this computer's file manager is
  not pasted with `Ctrl+V` on the remote host: use the button or drop it on
  the tab.
- **SSH library version**: the full edition uses russh 0.65.1 instead of
  0.65.4 (see "Two editions"); the "hardened SSH" edition uses 0.65.4 and
  does not come with built-in RDP.
- **Import**: the PuTTY and MobaXterm formats were implemented from their
  documentation and tested with hand-written sample files, not with real
  exports. From MobaXterm, SSH gateways are not imported (you are told, so
  that you can add them as jump hosts), nor are the types GodRemote does not
  have. OpenSSH's `Include` and `Match` are not followed.
- **Folders with values**: changing a folder does not affect tabs that are
  already open, only new connections (except the color, which changes at
  once, and the permission for old SSH algorithms, which applies when
  reconnecting).
- **Tree: drag, colors and marks**:
  - Dragging only works in the full tree, one item at a time. From
    Favorites, Recent, saved views or search results nothing is dragged;
    there, **Move to** is still the way.
  - A drop cannot be undone, just like "Move to".
  - **Color** does not appear in the menu of shared folders or of what an
    inventory folder generates. The inventory folder itself changes its
    color from **✏ Edit folder…**.
  - In the host settings, the color checkbox still says "tab" ("Custom
    color for its tab"), although it now also colors the tree.
  - If a jump host no longer exists or the jump hosts form a loop, the mark
    stays and the tooltip warns about it with ⚠.
  - The marks only appear in the tree: not in the command palette nor on
    the tabs.
  - Not tried by hand: real shared folders (it uses the same checks as
    "Move to").
- **Tags, favorites and views**:
  - A host's tags are synced as a single field: if two of your computers
    give it different tags at the same time, it is a conflict that shows
    both lists and the one you choose wins whole; they are not merged.
  - `#tag` requires the whole tag (not a part of it). There are no OR or NOT
    operators.
  - Tags have no spaces: at most 16 per host or folder, of 40 characters.
  - Views are sorted alphabetically, with no manual order, and there is room
    for 200 at most.
  - In "Run a command" and in the status dashboard opened on a view,
    choosing a folder in the drop-down leaves the view. Views do not appear
    in that drop-down: you have to open the window again from the view's
    menu.
  - The favorites of hosts in a shared folder you follow are kept when new
    versions arrive, but they are not synced with your other computers,
    because those folders are not synced.
  - If you change the favorite from the menu while that host's settings are
    open, saving the settings makes what they say prevail.
  - "Save as a host" from a recent quick connection does not replace that
    recent entry with the new host.
  - Your own copy of a shared host carries the tags it inherited from the
    folder already resolved.
- **Inventory folders**:
  - Clouds and Proxmox have not been tested against real accounts or
    clusters, only with the documented JSON of their tools.
  - The cloud session (`aws sso login`, `az login`, `gcloud auth login`) is
    started by the user in a terminal; GodRemote neither starts nor renews
    it.
  - One folder per profile or region, subscription or project. There is no
    grouping by zone or resource group: that goes in the notes (**📃 View
    notes**).
  - With no user in the folder or in the inventory, cloud hosts have no user
    and the connection fails at authentication: you have to set it under
    "User". Azure's `adminUsername` only appears in the notes.
  - Ansible without `ansible-inventory` does not read `group_vars` or
    `host_vars`, does not evaluate Jinja (an `ansible_host` with a template
    leaves the host out), does not decrypt Vault, does not import passwords
    and only understands jump hosts in the strict form described under
    "Security".
  - On Windows there is no `ansible-inventory`; INI and YAML files are read.
    If a command exceeds the time limit, a process it launched in turn may
    stay alive.
  - The favorites of generated hosts belong to each of your computers (they
    do not travel).
  - Proxmox asks for the address of 200 machines at most, 4 at a time. Each
    machine's command carries its node and its number, taken from the
    node's own answer and checked first (letters, digits, dots and hyphens;
    a number). Automatic updates never ask for a password or accept a new
    server key: "Update now" is needed the first time. If the key has
    changed, "Update now" does not ask either: you have to connect to that
    node.
- **Integrated title bar**:
  - On Windows 11 the snap layouts menu does not appear when hovering over
    maximize, and the system window menu (Alt+Space) may be missing.
  - On Linux it depends on the window manager allowing the application to
    ask to move and resize (`_NET_WM_MOVERESIZE`); it has only been tried
    with openbox, and not on Wayland.
  - It is not offered on macOS.
  - It has not been seen working on Windows: the shadow, maximizing without
    the system bar and the double-click have only been compiled.
- **The window, the way you left it**: on Linux with X11, when maximized, it
  shows for an instant at its normal size. On Wayland it has not been seen
  working. macOS full screen is not remembered.
- **Light theme**: black on the terminal's colored backgrounds (htop's
  headers and bar) stays at about 3.4:1; if those colors were made lighter,
  they would no longer read as text on a background.
- **Tabs in their own windows**: each detached window is repainted along
  with the main one, so with many open everything is somewhat slower. A
  detached tab cannot be renamed or duplicated (put it back first).
  Questions that are not the tab's (unsaved files, link warnings,
  diagnostics) appear in the main window, which is brought to the front. On
  Wayland the system places the windows its own way and only their size is
  remembered. Only tested on Linux with X11.
- **Narrower terminal**: when a terminal is left with fewer columns (a
  smaller window, larger letters, split view), the end of the lines already
  written is cut, and it does not come back when it is widened again.
- **Top bar menu**: the other shells under the "Local terminal" arrow and
  the latest recordings under "Tools" have no palette command: if those
  menus are hidden, they have to be shown again. Up to 4 levels of groups,
  256 items and names of 40 characters. What a newer version adds is kept
  but not drawn. Moving without dragging needs the right button.
- **Split view**: terminals only (no SFTP or desktops), 16 at most; in the
  tiled layout each terminal has a reduced header.
- **Workspaces**:
  - A workspace saves the same things that are reopened on startup: yes,
    terminals, file browsers and followed files of saved hosts, built-in
    desktops and local terminals (with the shell from the settings); no,
    containers, quick, temporary or link connections, the remote file
    editor, comparisons, the X server or the version's news; nor what was on
    screen or other windows. For each file browser, its folders are saved.
  - Only one status dashboard fits at a time: the workspace's replaces the
    one that was open.
  - "Close what is open" closes tabs; tunnels that are already running and
    the dashboard stay.
  - Added next to other tabs, the tiled layout becomes the workspace's.
  - `godremote --workspace` on startup opens only that workspace: neither
    the tabs from last time nor the startup one.
  - "Open this workspace on startup" is synced like "reopen the tabs", so it
    applies to all your computers.
  - Names do not repeat (ignoring case and accents). If sync brings two
    identical ones, `--workspace` asks you to rename one.
  - Untested: remote desktop tabs inside a workspace (they go through the
    same path as the restore on startup) and the status dashboard of a saved
    view.
- **Automatic reconnection**: terminals and SFTP browsers; in Telnet a
  dropped connection cannot be told apart from a normal close, and there is
  no retry, and in FTP a drop is not noticed until the connection is used.
  By default it makes 6 attempts (about 2 minutes): after sleep with a slow
  VPN it may give up; it can be raised to 50 in **⚙ Settings →
  Connections**. While a reconnection waits for the vault to be unlocked,
  the tab header keeps saying "Reconnecting in 1 s (attempt N of M)".
- **With GodRemote minimized**, reconnection, tunnels, scheduled copies, watched
  files, desktop notifications and the vault's lock carry on. Once it is
  locked, whatever needs a saved password cannot continue until it is opened.
  This has been tried by minimizing the window on Linux with X11; not on
  Windows, macOS or Wayland.
- **Keepalive**:
  - With "0 unanswered", a dead connection is only noticed when typing or
    when TCP gives up, which can take minutes.
  - If the network drops in the middle of a very large send (for example, a
    huge paste), the SSH keepalive can be held back until TCP gives up.
  - On Windows versions before 10 (1703) the number of TCP keepalive probes
    is not set: the system's stays. The TCP keepalive on Windows and macOS
    has only been compiled.
  - Untested: servers that really do not answer keepalives and real sleep
    of the computer.
- **Old SSH algorithms**: the SSH library has no DSA host keys (`ssh-dss`),
  no arcfour or blowfish ciphers and no `hmac-md5` or `hmac-sha1-96`: if a
  host only speaks those, the message says there is nothing in common. A
  group exchange of less than 2048 bits or an RSA host key of less than 1024
  does not work either. What is allowed in one tab only does not hold for what
  connects on its own (watched files, scheduled copies). Tested with OpenSSH
  9.6 configured with only the old ones, not with a real switch or router.
- **tmux**:
  - tmux and a POSIX shell (`sh`) are needed on the server. On hosts without
    them (Windows, network devices) the normal shell opens.
  - Session names you type only accept unaccented letters, digits, `_` and
    `-`; dots and colons are changed to `_`, as tmux itself does. Server
    sessions with other characters (spaces, accents…) are shown, but cannot
    be chosen.
  - If you switch session from inside tmux (prefix + s), GodRemote does not
    notice: on reconnecting it goes back to the last one chosen with it.
  - Inside tmux the screen belongs to tmux. GodRemote's scrollback, search
    in the scrollback, the command history, the command-finished notice and
    "Follow the terminal" may not see what happens inside; tmux's scrollback
    is browsed with its prefix + [.
  - Shells that were already open in the session keep the variables of the
    first connection (`SSH_AUTH_SOCK`, `DISPLAY`), so the forwarded agent
    and X11 may not reach them after reconnecting. That is how tmux works.
  - With **Ask**, if the session query does not answer in time (5 s), the
    normal shell opens. With a fixed session it tries to go in anyway.
  - "created …" uses the server's clock.
  - Tested only against OpenSSH 9.6 with tmux 3.4 on Linux; not with old
    versions of tmux or with fish or csh login shells.
- **Containers**:
  - Tested with real Docker 29 and Podman 4.9, on this computer and over SSH
    (and rootless Podman). Kubernetes only with a simulated `kubectl` that
    answers in the real format: not tested against a cluster.
  - A POSIX shell (`sh`) is needed on the host: it does not work with
    Windows servers running OpenSSH.
  - The tools are looked up in the `PATH` of an SSH session without a
    terminal, plus `/usr/local/bin`, `/usr/local/sbin`, `/snap/bin` and
    `/opt/homebrew/bin`.
  - Kubernetes: always `kubectl`'s current context and never with sudo;
    only shell and log of the pods' regular containers (neither init nor
    ephemeral ones), no actions on the pods.
  - Docker and Podman: only start, stop and restart; a paused container
    cannot be resumed from the window.
  - Images without a shell cannot be entered. Container tabs are not
    reopened on startup; in them, "📂 SFTP" opens the host's SFTP, not the
    container's.
  - With "Use sudo", `sudo` resets the environment: variables such as
    `DOCKER_HOST` do not reach docker.
- **Follow the terminal**: it depends on the shell announcing its folder; in
  `zsh`, `fish` or minimal shells it may need to be configured.
- **Remote editing with this computer's editor** (**📝 Edit**):
  - To tell whether the file has changed on the server, its date and size are
    compared; a change that leaves both the same goes unnoticed. In FTP it
    depends on what the server reports.
  - On Windows, the files that run on a double click (`.bat`, `.js`, `.ps1`,
    `.py`, `.sh`…) open in Notepad, so that a script from the server does not
    run on your computer. If a known editor is associated with them (VS Code,
    Notepad++…), in that one; and if you have set one in **⚙ Settings → Files
    and logs**, always in it. On macOS, the ones that launch something
    (`.command`, `.terminal`…) go to the text editor. This has only been
    checked with automatic tests.
- **Remote file editor**:
  - At most 4 MB per file and 20,000 bytes per line. Lines over 4000 bytes
    are shown without highlighting.
  - UTF-8 only (with or without BOM). Latin-1 or UTF-16 are edited with
    **📝 Edit**.
  - The text area is GodRemote's own: screen readers do not read the text,
    the input method (IME) has only been tested with simulated events, and
    the selection cannot be dragged.
  - Undo keeps at most 64 MB of changes or 1000 steps; the oldest is
    forgotten.
  - Find goes through the whole file every time the search text changes:
    with 4 MB, about 10–15 ms per letter.
  - There are no multiple cursors, folding, autocompletion or local files.
  - Highlighting is approximate, line by line: it does not recognize shell
    heredocs or YAML `|` and `>` blocks.
  - A change on the server is detected by size and date, with 1 s
    resolution: a change of the same size within the same second as the
    load goes unnoticed.
  - Replacing the file creates a new one, so hard links are lost and, except
    as root from sudo mode, so are ACLs and extended attributes. If the
    owner cannot be kept (we are neither root nor the owner), it is
    overwritten in place and you are told.
  - A file deleted on the server and saved with "Overwrite" is recreated
    with permissions 600.
  - The same file opened through two different links takes up two tabs.
  - The "Save a copy on this computer…" dialog blocks the window while it is
    open, like the application's other file dialogs.
  - Untested through jump hosts (bastions) and with an SFTP server other
    than OpenSSH.
- **SFTP**: resuming takes what is already in the destination as good (there
  is no checksum). Normal transfers do not keep the file's date; sync does.
  Sync stops at the first error, does not follow symbolic links or special
  files (it lists them as "not synced") and applies the same mode to files
  and folders in the recursive permission change. Drag and drop has been
  tested on Linux (X11) with a synthetic source, not from a real file
  browser nor on Windows, macOS or Wayland.
- **SFTP between servers, compare and bookmarks**:
  - Copying between servers passes the data through this computer: it goes
    at the speed of the slower of the two connections. There is no direct
    copy between the servers.
  - It does not keep the source's date or permissions, as with uploads and
    downloads. It does not copy symbolic links or special files inside a
    folder, or names that are not UTF-8 or contain a backslash. Nothing is
    written through links in the destination: that item gives an error.
  - Compare and sync only work between this computer and the server on the
    right; they do not compare two servers with each other.
  - What is dropped from the system's file manager always goes up to the
    right pane.
  - The left pane opens its own connection even if that host already has
    another tab open, so it authenticates again. Each host's last folder is
    only remembered while GodRemote is open (tabs that are reopened do go
    back to theirs).
  - There is no longer a copy to "another open SFTP tab": you choose the
    host on the left.
  - The left pane with FTP has only been tested automatically (not by
    hand), and through jump hosts or the proxy, with KeePass, Bitwarden or a
    second factor, it has not been tested.
  - The contents checksum needs the server to allow running commands and to
    have `sha256sum`; otherwise it compares by size and date and tells you.
    With a `sha256sum` without `-z` (BusyBox's, which has not been tested),
    names with a line break or a backslash are left unchecked. On
    cancelling, the `sha256sum` running on the server may finish that file.
  - The bookmarks of a shared host are the ones its owner publishes. Those
    of a quick connection are not saved.
  - Untested: a Windows server and copying to a destination behind jump
    hosts (bastions).
- **FTP**:
  - No active mode (`PORT`/`EPRT`), no `ftp://` links to open it from
    outside and no `godremote ftp …`.
  - The certificate authorities are the Mozilla ones the program ships
    with, not the system's: a certificate from a company's own authority is
    asked about by fingerprint the first time. Certificate revocation is not
    checked.
  - With `LIST` (servers without `MLSD`, such as vsftpd) the listing date is
    approximate and taken as UTC. Comparing and syncing ask for the exact
    date of each file with `MDTM`: slower with many files.
  - Setting the date when syncing needs `MFMT` or `MDTM` with a date (in
    vsftpd, `mdtm_write=YES`, which is the default). Otherwise uploaded files
    show up as different again in the next comparison.
  - A `LIST` line in an unusual format does not appear. In the Windows
    format, leading spaces in the name are lost.
  - Cancelling closes that connection (it does not send `ABOR`); another is
    opened when needed.
  - If a server requires TLS resumption on the data channels and it cannot
    be achieved, it gives error 522. In vsftpd it goes away with
    `require_ssl_reuse=NO`.
  - An FTP tab does not notice that the network has dropped until it is
    used: it then connects again without leaving the folder and, if it
    cannot, gives an error.
  - Tested automatically against vsftpd 3.0.5 and by hand against pure-ftpd
    1.0.50 (`MLSD`, `MLST`, `MFMT`, `SITE CHMOD` and resuming). The Windows
    listing format, only with unit tests. Untested: ProFTPD, FileZilla
    Server, IIS, the outbound proxy, and KeePass or Bitwarden with FTP.
  - In the "hardened SSH" edition there is no FTP: FTP hosts are shown and
    edited, but they do not connect.
- **Fonts**: a theme that asks for a font that is not installed uses the
  built-in one (and says so in the editor).
- VNC: no encryption (VeNCrypt/TLS) and no Tight encodings; the clipboard
  only supports Latin-1 text, as the protocol defines.
- Remote desktops: the Windows key and Ctrl+Alt+Del only from the buttons
  (in RDP, Ctrl+Alt+Del also with Ctrl+Alt+End); Ctrl+Alt together is
  treated as AltGr.
- **Type** can't know which layout the remote host uses. In RDP, if its
  session uses a different one from the one announced, the symbols change:
  choose it in the host's settings; and what goes as Unicode does not reach
  the console of a virtual machine open inside the desktop, which only
  understands keys. In a virtual machine's VNC console (QEMU, Proxmox) only
  what has a key on its keyboard gets there, the US one by default: no ñ, no
  € and no accents. In VNC the remote host's Caps Lock can't be turned off
  (in RDP it is turned off before starting). KeePass and Bitwarden passwords
  are not offered.
- **Built-in X server**: basic X11 protocol, BIG-REQUESTS, RENDER, SHAPE,
  RANDR (this one only reports: it does not change resolutions), XKEYBOARD
  and XInput 2.0. No XFIXES, MIT-SHM, XTEST, Composite, DAMAGE, SYNC,
  Present/DRI3, XINERAMA or GLX: anything that uses OpenGL does not work,
  and Qt 6, Chromium/Electron, Firefox and LibreOffice remain untested; for
  those, the system X server.
  - From XKB, the keyboard is served (map, names, controls, compatibility
    and state), with a single group; there is no geometry, indicators or
    `GetKbdByName`, and requests that change the keyboard are accepted with
    no effect.
  - From XInput there is only version 2.0, with one pointer and one
    keyboard: no smooth scrolling (the wheel arrives as buttons 4–7),
    touchscreens, gestures, barriers, "raw" events or device properties;
    from XInput 1 there is only the version and the device list.
  - From RENDER, some rarely used pieces are missing (the "disjoint" and
    "conjoint" operators are treated as the basic ones, convolution filters
    as "nearest", and there are no alpha maps).
  - There is no visual with transparency (ARGB), so there are no translucent
    windows, and GTK 4 floating menus appear with a black margin where their
    shadow would go.
  - GTK 4 without `GSK_RENDERER=cairo` is slow and may leave areas unpainted
    when resizing; that comes from Mesa when there is no MIT-SHM. Of GTK 4,
    `zenity` and `gtk4-widget-factory` have an automated test; `gtk4-demo`
    has only been checked by eye.
  - In its tab it works on a single screen, with a simple window manager:
    move, resize, minimize, maximize, bring to front and close. Full screen
    and dragging from GTK's own bars are implemented but untested with real
    applications. Animated cursors only have a unit test: they have not been
    seen on screen.
  - Separate windows are experimental and off by default. They are only
    tested on Linux with X11 (not Windows, not macOS, not HiDPI, not
    multiple monitors): with an automated test, `xterm`; by eye, GTK 3 and
    GTK 4 applications and a `yad` dialog; not with Qt 5, Tk, Motif or Java,
    nor without a window manager, nor through a real SSH connection. On
    Wayland they are not available: the fallback to the tab is implemented,
    but has not been seen on a real Wayland. Dialogs are not tied to their
    window and may end up behind it. Minimizing or maximizing from the
    system frame is not reported to the application. Shaped windows appear
    rectangular. With monitors to the left of or above the main one
    (negative coordinates) the mouse does not reach properly. One X pixel
    equals one interface point, so with HiDPI or zoom they will appear
    scaled. Dragging from GTK's own bars is done by the system and takes a
    few frames to start, and the image cursor is painted in software inside
    the window.
  - Text in the basic protocol is drawn with two built-in fonts (one
    fixed-width and one proportional), whatever X font is requested, so its
    metrics do not match those of a traditional X server to the pixel
    (applications that bring their own glyphs through RENDER, such as GTK,
    Qt or `xterm -fa`, do not notice).
  - In classic Xlib applications (Tk, Motif) only Latin-1 typing has been
    tested: the "€" did not arrive in the test, which was run without a
    UTF-8 locale.
  - Large selections (over 1 MB) are not transferred.
  - `xdotool` finds and inspects windows, but cannot type or click (XTEST is
    missing).
  - A hostile application cannot bring GodRemote down or exhaust its memory,
    but it can keep the X server busy for a while. Performance has only been
    measured locally, not over a real network.
  - None of the new features (cursors, minimizing, XKEYBOARD and XInput,
    separate windows) have been tested on Windows or macOS.
- **SSH agent and Pageant**: with Pageant (PuTTY), authentication, key
  listing and agent forwarding are implemented and compile for Windows, but
  have not been run. The OpenSSH agent, forwarding included, has not been
  tested on Windows either. The "SSH agent path" has been tested with an
  OpenSSH `ssh-agent` listening at a path of its own, not with the Bitwarden,
  1Password or KeePassXC agents.
- **SSH certificates**: user certificates only; host certificates are still
  not supported. When importing from OpenSSH, `CertificateFile` is not read.
  Folders have no certificate field: with the folder's key, only the
  `-cert.pub` found next to it is used. Certificates are neither generated
  nor signed. Certificates for `-sk` keys have not been tested.
- **Second factor (TOTP)**: time-based codes only, no HOTP or push
  notifications. Autofill depends on the text of the prompt ("verification
  code", "código de verificación", "OTP", "one-time", "token", "passcode"…);
  if the server asks in some other way, you are asked by hand. The clock
  needs to be accurate. There is no QR reader. Any text made of letters is
  valid base32, so a miscopied secret is not always detected when you type
  it. With long periods, if the current code has already been used and the
  next one is more than 45 s away, you are asked by hand. A second step that
  is not password or keyboard-interactive (two keys, GSSAPI) fails with a
  message that says so.
- **FIDO2 keys**: only through the agent; GodRemote does not talk to the
  security key (it does not generate `-sk` keys or ask for the PIN). Tested
  without hardware: with a security key simulated in software and with
  `sk-dummy`, OpenSSH's test provider; never with a physical key (real
  touch, PIN, key unplugged).
- **Server whose key changes**:
  - An `ssh` older than 8.5, which also checks the address, may warn about
    it if the line had both a name and an address: the previous key is still
    there.
  - If you close the detached window of an SFTP, FTP, RDP or VNC tab with
    the question open, the question moves to the main window. A terminal's
    question closes with it.
- **Outbound proxy**: HTTP `CONNECT` with basic authentication and SOCKS5
  with no authentication or with user and password; no NTLM or Kerberos, no
  chained proxies and no automatic configuration file (PAC). The external
  RDP client does not use it. In Telnet there is no per-host "direct
  connection".
- **Connection diagnostics**:
  - The negotiated algorithms are only known if the key exchange finishes;
    with a changed host key, they are not.
  - Without testing authentication, if the server's key is new the user is
    sent to it (to find out which methods it accepts) even though the key
    has not been verified.
  - RDP opens three short connections to the same port. The certificate is
    only checked with the built-in client. RDP and VNC authentication is not
    tested: no password is sent.
  - Hiding is heuristic: it hides what appears in the host settings, the
    proxy and the user's folder, and every IP address or personal path. A
    name that only appears in an error message from the server may be left.
    In error messages, a host named like an ordinary word ("server") may
    replace that word.
  - The time of a step in which something is asked (password, second
    factor) includes how long you take to answer.
  - FTP: the data channel is tested with `LIST` even if the server has
    MLSD, and nothing is uploaded or downloaded. If the server only answers
    `FEAT` after logging in, its features are not seen without testing
    authentication. Unencrypted and without "Don't warn again", the
    authentication is not tested.
  - Untested: "Export report…" by hand; the outbound proxy (also with FTP),
    Telnet and serial with a real server or device (only with fake servers);
    KeePass and the second factor inside the diagnostics.
- **Settings window**:
  - The search box finds the sections by their titles, checkboxes, buttons
    and a few keywords, not by the help texts shown on hover. It shows the
    whole section, and collapsible sections (the shortcuts, the menu
    editor) do not expand by themselves.
  - The window size is remembered while GodRemote is open, not between
    launches (the chosen category is).
  - `Ctrl+F` only goes to the search box with the focus on the settings
    window; in a terminal it still belongs to the terminal.
- **Keyboard shortcuts**:
  - GodRemote also captures the application ones in a remote desktop,
    which does not receive them.
  - They are synced as they are between computers: a combination with Cmd
    (macOS) does not work on Windows or Linux.
  - On Windows, `Ctrl+Insert` arrives just like `Ctrl+C`: with nothing
    selected it also interrupts, and when captured in the editor it is
    recorded as `Ctrl+C`.
  - `Ctrl+V` with no text in the clipboard (empty or with an image) does
    nothing in the terminal, even if it has been removed from "Paste": the
    system does not deliver the event.
  - The right-hand Ctrl: egui does not tell it apart in its modifiers, so
    each Ctrl press is tracked. If you enter the window with the right Ctrl
    already held down, it counts as a normal Ctrl until released.
  - There is no shortcut to go to a tab by its number.
  - Untested on Windows and macOS (only the reasoning about how egui
    delivers them and the Windows build), and on Wayland.
- **Selection in the terminal**:
  - It is dropped when the terminal is resized.
  - What is rewritten inside a line (a progress bar, the prompt) does not
    drop the selection: whatever is now in those positions stays selected.
- **Option key (macOS)**: tested only with automated tests (there is no Mac
  for this in the manual tests or in CI).
  - As Meta, Option's dead keys are still handled by the system, and
    Option+Shift+digit sends Esc and the digit, without Shift.
  - In a remote desktop, Option with a key that does not type (F4, arrows,
    Tab) carries Alt, but it is released after each press: a repeated
    Alt+Tab while holding Option is not kept pressed between keys.
  - The snippet editor does not warn that an Option+key shortcut will not
    act on macOS; only **⚙ Settings → Keyboard and mouse** does.
- **AltGr on Windows**: if Windows presents AltGr as Ctrl+Alt (Ctrl and Alt
  really pressed, or a layout where AltGr is not detected), the windowing
  system does not deliver the character and nothing is typed.
- **Opening from outside**:
  - On macOS links do not reach GodRemote: the system delivers them with an
    event (`application:openURLs:`) that winit 0.30 does not pass on to the
    application. The command line does work. The schemes are left commented
    out in `Info.plist`, ready to be enabled: if they were declared now, the
    system would open GodRemote without the connection.
  - On Windows (untested), if another program is chosen for a scheme in
    Settings (Apps, Default apps), Windows uses that one; GodRemote says so
    in its settings, but cannot change it. The executable has no console:
    `--help` and `--version` appear in a dialog box, unless the output is
    redirected (`godremote --version > v.txt`).
  - On Linux, the generic `xdg-open` (without a desktop) does not understand
    the quotes in `Exec=`: if the executable's path has spaces or special
    characters, only desktops (GNOME, KDE…) will open it. Some desktops keep
    the program preference in a place of their own.
  - Single window: if the socket path does not fit (about 100 characters)
    and there is no `$XDG_RUNTIME_DIR`, each invocation opens its own
    window. Two simultaneous invocations with no window open may open two
    windows. Whatever arrives just as the window is closing is lost.
  - Host names in ASCII only (names with accents, in their `xn--…` form) and
    IPv6 without a zone (`%eth0`). From a Microsoft-style `rdp://` link only
    the host, port and user are taken. Matching with saved hosts compares
    the name as it is: it does not resolve aliases or tell a name from an
    IP.
- **Pasting several lines**: the question appears even if the remote shell
  supports bracketed paste (which already prevents immediate execution).
- **Commands on connect**: SSH only; they are written into the terminal as
  if typed, so they depend on the shell being ready (it waits until the
  greeting stops, or four seconds).
- **Another console on the same host**:
  - Each console uses one session of the connection and its server bar
    another: with OpenSSH's default `MaxSessions 10`, the sixth one already
    connects again (and says so).
  - When tabs are reopened (on startup, from a workspace or with
    `Ctrl+Shift+Z`), each one comes back with its own connection and, if the
    host has tunnels, those that do not carry them say the port is in use.
  - After a drop, the first one to come back carries the tunnels: closing it
    closes them.
  - It does not show the server's greeting (motd, "Last login"). If the
    shell's profile changes folder, the profile wins.
  - If you have jumped to another host with `ssh` inside the terminal, the
    new one opens on the tab's host.
  - On Windows servers it starts in the home folder. Also on those with no
    locale set, if the folder's name has accented capitals or Ñ.
- **Run on several hosts**: without a terminal (like `ssh equipo 'orden'`),
  so it is no use for commands that ask something; it keeps up to 512 KB of
  output per host; if it times out or is cancelled, the command may keep
  running on the server. When grouping, the line diff is limited to 4
  million cells (above that, the output is shown whole), and a truncated
  output is never grouped with a complete one.
- **Status dashboard**:
  - SSH hosts only, and full data only on Linux (`/proc`). A POSIX shell and
    being able to run commands are required; otherwise the host is listed as
    "no data", with its latency.
  - One window (one folder) at a time. Changing folder or reloading resets
    connections, history and charts, which live only in memory. Changes to
    the tree and the connection limit are applied on reload (🔄).
  - Each host opens its own connection and those of its jump hosts: N hosts
    behind the same bastion are N connections to the bastion.
  - With more hosts than allowed connections, each one is updated only when
    its turn comes and reconnects on every turn.
  - Credentials typed without saving them in the vault are not remembered:
    the next reconnection leaves the host at "credential missing".
  - The thresholds are common to all hosts, and load is only judged if the
    number of cores is known.
  - The fullest disk excludes, by type, tmpfs, squashfs, overlay, user FUSE
    and read-only ones, except the root.
  - Latency is that of an end-to-end SSH probe, not a ping.
  - On closing, the remote query ends at its next write, at most one
    interval later.
  - The window needs about 980 points of width.
  - Not verified: Windows (it is only known to compile), real servers that
    are not Linux or that run BusyBox (they have been simulated), a password
    as the credential (it was tested with a passphrase, which uses the same
    prompt), vault locking due to inactivity (it was tested by locking it
    from the palette), folders with hundreds of hosts, sessions lasting
    hours and, from the interface, hosts behind a jump host (these are
    covered in the automated tests).
- **Scheduled checks**:
  - One dashboard at a time: opening another folder's replaces the one that
    was watching in the background.
  - On each host the checks run one at a time; a slow one delays the others,
    up to its time limit.
  - The first 64 KiB of the output are judged and 2000 characters are shown.
    The text is searched literally, without regular expressions.
  - On servers without a POSIX shell the command is sent as it is: on
    timeout the server is only asked to stop it, and whatever it launched
    may keep running. With a POSIX shell, `sh`, `dd` and `cat` are needed on
    the server.
  - A pending notice from a host that is down stays active in the history
    until, when it comes back, the check passes.
  - Untested: the notice about changes arriving through sync with the
    dashboard open, servers that are not OpenSSH or have no POSIX shell, and
    csh or fish login shells.
- **Vault**: locking on inactivity looks at the keyboard and the mouse
  inside GodRemote, not at the system session. On Linux and macOS the time
  the computer spends asleep does not count; on Windows, it does. Sessions
  that are already open carry on; a reconnection that needs a saved
  password will ask for it (with a saved credential, it first asks you to
  unlock the vault).
- **Saved vault credentials**:
  - A credential has a single secret (password or passphrase); the TOTP is
    still per host.
  - The status bar counts the vault's secrets, and a credential is 2 or 3 of
    them.
  - If a credential is deleted on another synced computer, the host's
    settings show "(credential deleted: choose another)" and you are asked
    when connecting.
  - Converting another host's password happens when you press the button,
    not when saving the settings: cancelling the settings afterwards does
    not undo it (the source host keeps the same password, now as a
    credential).
  - Identical passwords of different hosts are not merged by themselves,
    nor one identical to an existing credential.
  - If the source host's password was changed at the same time on another
    of your computers, the sync asks about the vault; if that side wins, the
    new password stays as an unused own copy and has to be changed in the
    credential.
  - If the source host's settings were open with another password typed,
    saving them keeps that one and drops the credential.
  - **Copy the password only** does not copy the user.
- **Unlocking the vault with the system**:
  - On Linux it needs `secret-tool` (`libsecret-tools` package). If the
    keyring is locked, it is the desktop that asks for its password. KWallet
    has not been tested.
  - Users have seen Windows Hello working; the CI has no Hello, so there is
    no automated test. Hello is only a gate: a program running under your
    account could decrypt what is stored.
  - macOS is experimental and has not been seen working: it has only been
    built. Since the application is not signed with a developer identity,
    the keychain may ask for permission again after each update.
  - After the inactivity lock the dialog does not open by itself (as
    before): the system is asked when you open it.
- **KeePass**:
  - The decompression of the database is not bounded, because the library
    does it in one go (the file is limited to 64 MiB).
  - YubiKey and Steam TOTP codes are not supported.
  - In KDBX 3, a database damaged in its body looks the same as a wrong
    master password.
  - With `mstsc` (Windows) KeePass is not consulted.
  - If the server rejects the KeePass password, the one typed by hand may be
    saved in the vault; it will only be used when KeePass is not available.
  - The master password prompt when connecting comes with "Save in the
    encrypted vault" checked, like any password.
  - Untested: RDP with KeePass end to end (there is a unit test for the user
    and password) and hosts behind jump hosts.
- **Bitwarden**:
  - The `bw` session (logging in, two-step verification, server) is handled
    by the user in a terminal; GodRemote only unlocks and locks.
  - GodRemote and the user share the same `bw`: GodRemote's `bw lock` also
    locks whatever you had unlocked in your terminals, and if you lock or
    unlock `bw` on your own, GodRemote asks for the master password again.
  - Each read starts `bw`, a Node.js program: about a second. The calls go
    one at a time, so many connections at once take a while.
  - `bw` goes out to the network on its own: it does not use GodRemote's
    outbound proxy (it uses its own `HTTPS_PROXY` variables) and it requires
    HTTPS. With your own certificate, `NODE_EXTRA_CA_CERTS` is needed.
  - Copies in memory that are not zeroed: the entry's password, while the
    connection lasts (just as with KeePass); the master password and the
    key, in the environment of the `bw` process (which any process of the
    same user can read while the call lasts) and in internal copies when it
    is launched; and whatever the egui text field keeps.
  - If GodRemote is killed it does not get to run `bw lock`. Even so, the
    session key only existed in its memory, so nobody else can use it.
  - Steam TOTP keys (`steam://`) and HOTP do not work.
  - On Windows, with npm's `bw.cmd`, the search may reject some characters
    (quotes, `%`).
  - Tested against a real Vaultwarden 1.37.5 with `bw` 2026.11.1 and with a
    fake `bw`; the entry that asks for the master password every time, only
    with the fake one. Untested: Windows and macOS at run time (in
    particular, npm's `bw.cmd` and the `bw login` terminal on Windows), the
    bitwarden.com service and organization entries.
- **The status bar's tunnel**: there can be only one favorite. If the sync
  merges a favorite set on each computer, the first one in the manager's
  list wins. The application's notices take that place while they last, so
  during a burst the tunnel takes a while to come back; if more than 32
  arrive without time to show them, the oldest are lost.
- **The server bar's summary** shows at most two warnings even if more
  would fit; the rest go in the "+N", whose tooltip lists them.
- **Mouse selection in the browser**: the rectangle only marks what is
  visible; it does not scroll the list while dragging. For the rest there
  are `Ctrl+A` and Shift+click.
- **The browser's sudo mode**: it needs OpenSSH's `sftp-server` on the
  server and a user who can run it with `sudo`. It does not work with other
  SFTP servers nor with a `sudo` that does not take `-n`/`-S` (BSD and
  `doas` untested), and in FTP it does not exist. While it is on, the pane
  sees and touches the server as root, transfers included. Copying to a
  server not open in a pane does not use it. The password is not stored: on
  turning it on again it is asked for. A root file's attributes are copied
  with GNU `cp`: where it is missing (BusyBox, BSD), if sudo does not let the
  user run `sh` (or asks for a password for that and not for the
  `sftp-server`), or if someone other than root can write to its folder, the
  file is saved without them (with the ACLs that folder gives to what is
  created in it, if it hands out any), and you are told if the host uses
  SELinux (not tried on one that really has it). `chattr` flags and hard links
  are lost, and a file mounted in place (such as `/etc/hosts` in a container)
  cannot be saved: you are told and it stays as it was. **👁 Watched files**
  and comparing folders by content always run as the user. Changing
  permissions recursively and a sync's deletions still stop at the first
  failure, saying which. At most 100 failures are detailed per operation.
- **Browser profiles**: the list measures the folders by walking them, so
  with a very large profile it takes a moment and, past about 200,000
  entries, it shows "more than X". It does not follow symbolic links. The
  "used on …" date is that of the most recent file inside, not a usage log.
- **🔄 Reconnect**: a reconnected terminal starts with an empty scrollback,
  because it is a new session. It is not there for local terminals, the
  built-in X server screen or the editor.
- **Input when connecting to a remote desktop**: if the server renegotiates
  the capabilities right after activating the session (those that impose
  their own desktop size do), there are a few milliseconds in which
  whatever is sent is discarded. The keyboard locks and the pointer's
  position are told to it again when that ends, so they recover; a key
  pressed in that window would be lost.
- **The remote desktop's pointer**: it is handed to the system at its real
  size, so it does not scale with the remote image. In a detached tab and
  in the X server's loose windows GodRemote draws it and it does scale. On
  Windows it could not be checked that an image pointer keeps its
  transparency.
- **The terminal's dim text**: it is not lightened beyond what the remote
  program chose. If the color it sends already had poor contrast with its
  background, it is left as it is instead of being dimmed further, but it is
  not improved either. Contrast is measured against the cell's background:
  with a decorative backdrop behind the terminal, cells with no background
  of their own are measured against the theme's color.
- **The terminal's zoom**: it belongs to each tab and is not saved; on
  reopening it, it goes back to the theme's size. It has no keyboard
  shortcut.
- **Numeric fields**: the mouse wheel does not change them on purpose, so
  they are not moved while scrolling a window; use the arrows, type the
  number or drag sideways.
- **Tunnel manager**: one tunnel per connection (two tunnels to the same
  host open two SSH connections); it does not count the connections or the
  traffic that go through each tunnel.
- **Tunnelled browser**:
  - Chromium-based browsers only (Chromium, Chrome, Edge, Brave). Firefox
    does not take these flags and is not offered.
  - The SOCKS5 proxy has no authentication, because Chromium does not
    support it (see "Security").
  - With a self-signed certificate (Proxmox and friends) you get the
    browser's usual warning and have to accept it by hand, once per profile.
  - A host's profile is not deleted by itself when the host is removed from
    the tree.
  - If GodRemote ends abnormally (a `kill -9`, a graphical session closing),
    the browser window can be left open; without the proxy it reaches
    nowhere, but it has to be closed by hand.
  - The "Quit GodRemote?" question counts sessions and tunnels, not open
    browsers: those are closed without asking.
  - Not tested by hand on Windows or macOS: only compiled.
- **Links**: only web addresses, written as such or marked by the server
  (OSC 8); file paths are not recognized. If the line of an address written
  as such starts above what is visible on screen, the visible part is not
  recognized as a link. If the click that brings GodRemote to the front
  lands on a link, it opens it.
- **Clipboard from the server (OSC 52)**: there is a single clipboard (the
  primary and secondary selections go to it too). More than 1 MiB is
  discarded. With "Ask" only the last request of each tab is remembered. In
  tmux, `set -g set-clipboard on` is needed. Untested over a serial port.
- **Links with their own text (OSC 8)**:
  - Only `http`, `https` and `ftp`. The `file://` ones from
    `ls --hyperlink` are not opened: the file is on the server.
  - The link is tied to the cells where it was written. Whatever moves the
    text without erasing it (scrolling regions with a top margin, inserting
    or deleting lines, `ESC M`) or erases it makes the link **disappear**,
    not move.
  - If a cell no longer holds the same character, it stops being a link: a
    false one never appears. But if a program writes exactly the same text
    in the same place again without erasing first, it is still shown as a
    link.
  - When the window is narrowed, the part that does not fit is lost, because
    vt100 truncates the rows.
  - At most 500 live links, 1000 cells per link and 50,000 in total, and
    addresses of up to 2048 characters.
  - A recording started in the middle of a session does not include the
    links that were already on screen.
  - In tmux, tmux 3.4 or later and `terminal-features … hyperlinks` are
    needed.
- **Moving between commands (OSC 133)**:
  - The shell integration is needed on the machine where the shell runs. It
    has only been tested with the bash (5.2) and zsh (5.9) snippets; not with
    fish 4 or PowerShell.
  - tmux 3.4 does not pass these marks on, so inside tmux there is no
    navigation and there are no marks in the margin.
  - Tools that rebuild the prompt on every command (starship, powerlevel10k,
    oh-my-posh) lose the `PS1` wrapper: use their own OSC 133 option.
  - Only on the normal screen. After `clear` or "Clear scrollback", earlier
    commands are forgotten. 2000 commands are remembered.
  - There is only a mark in the margin if the shell said where the output
    started and with what code it finished; an empty Enter leaves no mark.
- **Images in the terminal**:
  - kitty: no animation, no Unicode placeholders (`U=1`, what chafa uses
    inside tmux) and no relative placements. Only direct transmission is
    accepted: reading a file, a temporary file or shared memory on this
    computer (`t=f`, `t=t`, `t=s`) is refused. All images are drawn below
    the text.
  - iTerm2: inline images only (`inline=1`); a file to download is not
    saved. No `MultipartFile`. Formats: PNG, JPEG, GIF (first frame only),
    BMP, WebP and TIFF.
  - sixel: the P1 aspect ratio is ignored (the raster attributes' one is
    honored); 1024 color registers; redefining a register doesn't change
    what's already drawn.
  - What moves text without erasing it (inserting or deleting lines,
    scrolling a region that doesn't start at the top) removes the image if
    it moves its whole visible area, and leaves it where it was if it moves
    only part of it.
  - Limits: each image is kept at 4096 pixels a side and 8.4 megapixels at
    most (and never at more than twice its displayed size); "Copy image" and
    "Save image…" give that version, not the original. Per terminal, 256
    images and 64 MiB (the oldest are dropped). Each sequence at most 16 MiB
    (sixel), 48 MiB (kitty and the tmux passthrough) or 32 MiB (iTerm2).
  - The size in pixels reported to the server is that of the font of the
    last terminal painted (with different fonts in the split view it may be
    off); it isn't reported over Telnet or serial.
  - When a recording is played, the image takes the cells it needs with the
    player's font; a recording started mid-session doesn't include the
    images already on screen.
  - Turning the setting off removes the images shown, and they don't come
    back when it's turned on again.
  - Not tested: serial ports, Windows and macOS at run time, Wayland without
    XWayland ("Copy image"), `kitten icat`, iTerm2's `imgcat`, mpv and
    terminal file managers (ranger, yazi, lf).
- **Highlighting**: the rules are the same for all terminals. A four-number
  version (`1.2.3.4`) cannot be told from an IPv4 address. Text with
  double-width characters (Chinese, Japanese) is not found in the terminal.
  In **📜 Follow**, whatever is inside a web address is painted too.
- **Activity notice**: only in terminals, in followed files and, in a file
  browser, when a file you are editing outside has also changed on the
  server; a program that writes non-stop (`top`, `tail -f`) keeps its tab
  marked all the time.
- **Triggers**: they work on lines, so they do not see what a full-screen
  application draws. A line on which you press a key stops being watched
  until its line break. With a flood of output only the last 2000 lines of
  each frame are looked at. The "bell" makes no sound: it is the 🔔 mark and
  the request for attention in the taskbar, and the latter could not be
  verified (it was tested without a window manager).
- **Command-finished notice**: without OSC 133 it is a heuristic, which may
  notify about a program that goes quiet after ": " or "> " and does not
  recognize unusual prompts unless the history has already seen them. With
  OSC 133, whatever runs inside a command in progress (another shell opened
  with `sudo` or `ssh` that does not mark its commands) is neither notified
  nor noted down. The minimum threshold is 5 s. It has not been tested with
  shells that come with OSC 133 out of the box (fish, kitty…), only with a
  hand-made bash integration.
- **Recording and player**: what is typed is not recorded; anything that is
  not UTF-8 is replaced. The initial capture does not include the
  scrollback. Going backwards redoes the playback from the beginning, spread
  over several frames; with huge recordings it takes a while. Limits when
  opening: 256 MB, 2 million events and 8 MB lines; pauses longer than an
  hour are shortened to an hour. It does not read asciicast v1. Version 2
  has been cross-checked with asciinema 2.4 in both directions; version 3,
  only with hand-made files following the specification. The system dialog
  for choosing a `.cast` could not be tested (the menu list could).
- **Command history**: without OSC 133 it cannot tell the shell from other
  programs with their own prompt (mysql, python): what is typed into them is
  noted down too. If your shell's prompt ends in `:` or `?`, it is taken for
  a question and nothing is noted down. Only hosts in the tree and local
  terminals; quick connections are not covered. If you jump from a terminal
  to another host with `ssh`, its commands are recorded under the tab's
  host. Of a multi-line paste only the first line is recognized; of a
  multi-line bracketed paste, none. If you type two commands before the echo
  of the first one arrives, neither is noted down. With a right-hand prompt
  (zsh) the command is cut off at 10 consecutive spaces. Commands longer
  than 1000 characters are not saved. From the interface it has only been
  checked with the local terminal; with SSH hosts, in the automated tests.
- Info bar: only in SSH terminals (not in Telnet, serial or the local
  terminal) and designed for Linux servers; on Windows it gives no data. A
  server that limits sessions per connection to one (`MaxSessions 1`) does
  not allow the channel it needs to be opened.
- **Server info bar per host and warnings**:
  - The host's own settings travel with it (sync and shared folders), with
    the paths validated the same way as when typed. Those of hosts from
    shared or inventory folders cannot be changed, but the general ones
    can.
  - **Apply to all hosts** does not touch the hosts that already have their
    own.
  - A disk that was not asked for can take up to a minute to warn when it
    fills up; the CPU warns after about 15 seconds above the threshold.
  - On macOS or BSD servers, the check of the other disks uses `mount`
    instead of `/proc/mounts`, and it has not been tested against a real
    one.
  - If the host's settings and the bar's window are open at the same time,
    whatever is saved last wins.
- **Detail panels of the info bar**:
  - Each process's % CPU is the one `ps` gives. On Linux it is the average
    since the process started, not the current usage as in `top`.
  - On servers without `/proc` (BSD, macOS) there is no memory, network or
    per-core usage, and the panel says so; processes, disks, users, load and
    system are there. Those servers and BusyBox have only been tested with
    recorded outputs, not against a real server.
  - With BusyBox's `ps` (Alpine…) the process list may not appear.
  - The user list is `who`'s, which in containers and on some systems does
    not record sessions.
  - A hung `df` (a dead NFS) leaves the disks panel waiting.
  - The detail opens one more channel on the connection, so it does not work
    with `MaxSessions 1`.
  - Only one panel is open at a time in the whole window. If it does not fit
    above the bar (very short windows or halves), the content scrolls inside
    the panel.
- Terminal background: only the first frame of an animated GIF is used.
- Snippets: shortcuts only act with the keyboard in a terminal (not in a
  remote desktop or in SFTP).
- Broadcast: the keyboard, pasted text and snippets are repeated, not the
  mouse. Each terminal receives the same keys, but what they do depends on
  what it has on screen: it is best for all of them to be at the same point.
- Jump hosts: at most eight chained; each jump host authenticates with its
  own session (there is no SSH agent forwarding between jump hosts).
- No Mosh.
- **Sync**: tested with local folders standing in for the replicated folder,
  not with real Dropbox, OneDrive, Syncthing or network drives, nor with
  three or more computers at once. It uses a single file that is rewritten
  whole, and the merge is done on the interface thread: with themes or
  backgrounds with large images it may be noticeable. While the host or
  folder editor, or the snippets, themes or tunnels window, is open, what
  has been received waits until it is closed. Conflicts are resolved per
  whole item (mine or the folder's), not field by field. Restoring a backup
  on a synced computer propagates to the others like any other change,
  deletions included (they save their pre-sync backup). Combining vaults
  secret by secret requires the vault to be open.
- **Shared folders**: publications and subscriptions belong to each computer
  (the paths do) and are not synced. Jump hosts that go through hosts
  outside the folder do not work for whoever follows it (both sides are
  told); tunnels and commands on connect do not travel; "my user / my key"
  only apply to SSH/SFTP hosts; a common password for the whole folder
  cannot be set (on purpose). "Stop publishing" does not delete the
  published file. When you unfollow a folder with the vault closed, the
  saved passwords of its hosts are left orphaned in the vault viewer.
- **New version notice**:
  - The query uses the outbound proxy from the settings, not the system
    proxy (Windows or PAC). On networks that only let traffic out through
    the system's, it has to be configured in GodRemote; at least the reason
    for the failure is shown.
  - If the proxy needs a password and it is in the vault, the query fails
    while the vault is locked (it is shown and retried).
  - With two instances open at the same time, when the 24 h are up both may
    ask (at most one extra request).
  - The technical detail of the failure is only kept in memory: after a
    restart, the reason and the time remain.
  - The system's authorities are only used for this query and to download
    versions; FTPS still uses Mozilla's plus the fingerprint question.
  - Untested: reading the certificate store on Windows (only compiled), the
    macOS keychain, real sleep (only with a simulated clock) and a real
    company proxy such as Netskope (a gateway with its own authority, yes).
- **Updating itself**:
  - It works from 0.16 onwards: moving to 0.16 is done by hand. A build
    without the public key inside only tells you about new versions.
  - With the `.deb`, GodRemote leaves the command typed in; it does not run
    it.
  - On macOS, the system may not let the application be changed ("App
    Management", under Privacy & Security). When closing to update, the window
    may take a few seconds to go away, and it only goes back if the system
    cannot open the new application; if it closes as soon as it opens, it does
    not.
  - Tabs of connections that are not saved, containers, comparisons and files
    open in the editor do not come back after updating, nor does what was on
    the terminals.
  - If Windows shuts down with GodRemote open, nothing is installed: it is
    left for the next time you close it.
  - If it is installed on closing and the new version does not open the next
    time, the previous program is still next to it, named
    `GodRemote.anterior` (with `.exe` on Windows): just give it its name
    back.
  - A copy you compiled and moved to another folder with the name
    `GodRemote` cannot be told from a published one and would be updated to
    the official one: turn the checkbox off. Those in cargo's folder and
    those from `cargo install` are recognized.
- **Becoming root** needs `sudo` and a POSIX-like shell on the server: it
  types `sudo -i` and a line with `printf` and `id -u` into the terminal, so
  those two lines are visible, and in a shell that is not a Unix one (or while
  an application owns the terminal) it does not work. That the tab **stops**
  looking like root is noticed from what you type (`exit`, `logout`, Ctrl+D):
  an `exit` inside another program clears the warning too early —better that
  than saying you are root when you no longer are— and you only have to become
  root again. If you leave root by typing something GodRemote does not
  recognize (`kill -9 $$`, for example), the warning stays until you
  reconnect. The sudo password is used and let go, but while it is being typed
  it lives in memory like any other text in the interface.
- **What is dropped onto a terminal** is uploaded over an SFTP session of that
  tab's own on its same connection: if the server has no SFTP subsystem, it
  cannot be uploaded that way (the message says so). The home-folder question
  and the "already exists" one are only visible in the active tab: if you
  switch tabs, the upload waits until you come back to it. It is uploaded to
  the folder the shell announces (OSC 7 or the window title); if it announces
  one that is not the right one (because the running command changed folder
  without announcing it), that is where it goes.
- **Reopening a tab** opens it again, it does not bring it back as it was: the
  session is new, without its earlier contents. Only the last five are
  remembered, and only while the program runs: closing GodRemote forgets them.
  Temporary and quick connections are not reopened because they are not in
  the tree.
- **A pasted `ssh` command** is read with what GodRemote knows how to do:
  `~/.ssh/config` and host aliases are not looked at, of chained jump hosts
  (`-J a,b`) only the first is used, and the jump host has to be a host
  already in the tree. Repeated options keep the first one, and everything
  else is skipped and said so.
- **Dropping in SFTP**: when dragging between panes, the folder you hover over
  does not open by itself ("spring loading"); what you drop goes inside it,
  but to enter it you have to double-click. What is dropped from the system's
  file browser onto the tab is still uploaded to the remote folder being
  shown, not to the one under the pointer (the system does not give the
  position in the same way). The "do not copy a folder into itself" check only
  applies when both panes show the same saved host: two different hosts in the
  tree that in fact point at the same server are not recognized as the same
  place. And the lists do not show the `..` entry (the **⬆** button goes up),
  so you cannot drop something "in the folder above" without going there
  first.
- **Terminal grid**: the cell width is rounded to a whole screen pixel, so
  each letter can end up up to half a pixel closer or further apart than the
  font's natural advance. With small letters, or with the screen at a scale
  other than the system's, the text can look slightly tighter or looser than
  before, and in a window of the same size one or two more or fewer columns
  fit. The fix assumes the terminal font's advance is that of the "M": a font
  with ligatures or with kerning pairs between ASCII characters could still
  drift inside a long run (with fonts that are not fixed-width the terminal
  already paints character by character and is unaffected).
- **Pasted private keys** can only be chosen in a host's form, not in a
  folder's values (folders still define the key by its file path). They do not
  take an auto-detected certificate —there is no folder in which to look for
  the `<key>-cert.pub` next to it—, although a certificate given by hand is
  used, and they do not work for a FIDO2 security key (the text is only a
  reference and the key is what signs, through the agent). When pasting a key
  encrypted in PEM or PuTTY, what algorithm it is cannot be said until the
  passphrase is there; in OpenSSH it can.
- A **temporary connection** has no command history of its own, no file
  browser bookmarks, and cannot be powered on with Wake-on-LAN: all of that
  belongs to the hosts in the tree. It is not reopened on start and does not
  go into a workspace either, on purpose. If you quit before closing the
  external RDP client, its file stays in `rdp/`. The browser profile of a
  **quick connection** is not deleted by itself: it shows up as **orphan**
  under **⚙ Settings → Connections** and can be deleted there.
- **Wake-on-LAN** only sends to IPv4 broadcast or local-network addresses: to
  wake a host on another network its router has to forward the broadcast.
  There is no possible answer, so GodRemote can never claim the host has
  powered on; what it does is try the port of its protocol afterwards. If the
  machine does not allow sending to the broadcast address, the send fails and
  it says so.
- **Desktop notifications** on Windows and macOS **could not be tested**: only
  that they compile. On Windows the notification-area balloon is used (an icon
  appears while the notification is on screen) because Windows 10 and 11's own
  route (`ToastNotificationManager`) needs an application identifier
  registered in a Start-menu shortcut, that is, touching the installer. On
  macOS the notification is signed by the AppleScript interpreter
  (`osascript`), not by GodRemote, and whether you click it cannot be known:
  there the notification does not bring the window to the front. On Linux, if
  only `gdbus` is there and not `notify-send`, the notification is shown but
  it does not learn that you clicked it either; without either of them, or
  without a desktop session, there are no notifications and the settings say
  so. While a Linux notification waits for you to close it, a `notify-send`
  process stays alive (a few at most: only five go out per minute and they
  expire after 12 seconds). The transfer-finished notification is given when a
  file browser tab's queue empties, including when you cancelled it.
- The **crash report** cannot be guaranteed: if the program dies outright (the
  system kills it, it runs out of memory, the machine fails) no panic hook can
  help and no report is left. In released versions the executable ships
  without symbols, so the backtrace can be a list of addresses. A contained
  crash of a background task (the built-in X server, a twisted KeePass
  database, an image decoder) also leaves a report even though the application
  keeps working; that is why the notice says "GodRemote failed last time"
  and not "closed by itself". Only 3 reports per session are kept.
- **Following a file** asks for the file's size every second, so what is new
  can take that second to show up; the server does not announce it. It only
  works for SFTP, not for FTP. One followed as root does not come back by
  itself, neither after a drop nor when its tab is reopened. A rotated file
  is recognized if it becomes shorter than what has been read or if it
  disappears and comes back; if it is replaced by another one of **exactly
  the same size**, there is no way to notice. Lines are cut at 2000
  characters and only the last N are kept (adjustable); what goes is not
  recoverable. What has been received lives in memory: when you close it, it
  is lost unless it was saved. Its tab is marked with activity when lines
  arrive, but it has no bell and no desktop notification like a terminal.
  When it is reopened (on startup, from a workspace or with `Ctrl+Shift+Z`)
  the end of the file is read again, not what was on screen.
- **Comparing files** inherits the built-in editor's limits: up to 4 MB, no
  binary files and no lines longer than 20,000 characters (it says why
  instead of painting garbage). It compares line by line: it does not mark
  what changes **inside** a line. Lines wider than their column are trimmed
  (there is no horizontal scrolling or wrapping). If both files are large
  and different from top to bottom, their lines are not paired up: they are
  shown whole, one against the other, it says so, and then "this block"
  cannot be copied (the whole file can). Its tab is not kept in workspaces,
  does not reopen on startup and `Ctrl+Shift+Z` does not bring it back: they
  are two files, each with its own host, and reopening it would mean reading
  them again, by which time they might no longer be the same.
- **Scheduled copies** only run with GodRemote open; if a host's turn came
  while it was closed, the copy is made on start, as soon as you answer the
  vault. A task does not overlap itself, but several tasks can coincide and
  there is no cap on simultaneous copies. If the host needs a password that
  is not in the vault (or the vault is locked), the pass is not made: it
  says so in the result and does not hang. The stored reason for the last
  pass stays in the language it was written in. They are not synced with the
  user's other computers (their paths belong to this machine) and do not
  travel in shared folders.
- **Watching files on the server**: the looks only run with GodRemote open
  (on start, as soon as you answer the vault, whatever was due is looked
  at). For files over 4 MB only the date and the size are compared and no
  copy is kept, so for those it cannot show what changed. Only files on
  **saved** SSH hosts can be watched: not on a quick or temporary
  connection. Up to 50 watched files, with paths of up to 1024 characters. A
  change that leaves the file with the same content, the same size and the
  same date is indistinguishable from no change. It does not say **who**
  changed it: the server knows that, GodRemote does not.
- **Network profiles**: detection looks only at this machine's configuration
  (DNS suffixes, the wireless network and whether some names resolve), never at
  the network, so it cannot tell apart two places that look the same from the
  system; on Windows it only knows the computer's domain (`USERDNSDOMAIN`), not
  the full search list. A profile narrows the tree by filling the search box
  with a saved view, not with a filter of its own. A profile's jump hosts do
  not apply to remote desktops opened with the system's own client, which knows
  nothing about jump hosts. Up to 20 profiles.
- **Creating hosts from a list**: a pasted `ssh` command is understood just as
  in quick connect; odd options (`-o …`) are skipped and it says so. A pasted
  command's **jump host** must already be in the tree to be hooked up; if it is
  not, it says so and the host is created without a jump host. The color and
  the authentication are picked for the whole list, not per line.
- **Copy as ssh command**: it carries no secrets on purpose (no password, no
  keys pasted into the vault, nothing from KeePass or Bitwarden), and not
  the authentication method either: pasting it back uses whichever you pick.
  Of chained jump hosts, pasting it back only recovers the first one (the
  command does carry them all in `-J`). RDP, VNC, Telnet, serial and FTP
  cannot be written as an `ssh` command: it says so instead of copying
  something that would not work.
- **Activity panel**: it only counts what happens **in this GodRemote
  session**: nothing is saved to disk and, once the application closes, there
  is nothing running and no failure on record. A look at a watched file takes
  a moment and cannot be cut short: its row offers no "⏹ Stop" (stopping a
  particular file is still done in "👁 Watched files"). If a tunnelled browser
  closes because of a failure, its row ends up as finished rather than failed;
  the reason is reported in the status bar, where it was before. Transfer rows
  come from the browser's queue: once you close its tab they stop being
  counted, and from a tab with a great many of them only the 60 most recent
  batches are counted (ones in flight are never dropped). The broadcast shows
  as "running" while it is on, even when nothing is being typed. Up to 200
  rows.
- **Presentation mode**: it only changes what gets painted, so what was
  already written in the terminal when you turn it on (GodRemote's connection
  messages included) does not change. A name GodRemote does not know, inside a
  message from an outside program, is only hidden if it looks like a target:
  `user@host`, `scheme://host`, `//host/share` or `host:/path`. The host →
  "host-3" mapping lasts while GodRemote is open; on close it is handed out
  again by walking the tree, so a tree that hasn't changed gives the same
  numbers, and changing language with the mode on hands them out afresh (the
  placeholders carry the word of the language in use). Names and loose
  addresses are numbered separately: `host-2` and `10.0.0.2` may be different
  hosts. In the diagnostics window, the numbers on screen and those in the
  report copied with "Hide names and addresses" may not match.
- **English**: the translation has been reviewed by eye, window by window,
  on Linux; it has not been reviewed by a native speaker. Error messages
  that come from the operating system or from the libraries (almost always
  in English) are shown as they are in both languages. The screenshots in
  this document are in Spanish.
- **Theme following the system**: checked by hand only on Linux, with the
  GTK/GNOME desktop portal. On Windows and macOS it has been seen on the
  automated test machines, which are in light mode: the application starts
  there with the light theme (without detection it would stay dark). Dark
  mode and switching while running have not been seen on those systems. On
  Linux it is queried with the desktop's own tools (`gdbus`, `dbus-send` or
  `busctl`,
  and `gsettings`): without any of them, or without a desktop session, it is
  not detected and the fixed theme stays. It has not been tested with KDE
  Plasma.
- It has only been used by hand on Linux (X11). On Windows and macOS it is
  built, passes its automated tests on every change (the local terminal one
  among them) and the application is checked to open and paint its window
  (on Windows, on a machine without a graphics card, with DirectX's software
  mode), but the interface has not been operated there: still unchecked by
  hand are, for example, shell detection, dragging files from the file
  browser, agent forwarding on Windows and everything about Pageant. Nor
  have the status dashboard and its scheduled checks, the triggers, session
  recording and replay, the command history, the new X server features,
  sync, shared folders, the English interface, tags, favorites and views,
  grouped outputs, tmux, the remote file editor, KeePass, Bitwarden, the SSH
  agent path, the terminal's clipboard, OSC 8 links and command navigation,
  workspaces, connection diagnostics, FTP, inventory folders, copying
  between servers and comparing SFTP folders, what is new in 0.11 (dragging
  in the tree, the integrated title bar, the terminal's shortcuts and
  selection, the RDP keyboard layout detection, the keepalive, the saved
  credentials, the left pane with another server, the editor with 4 MB
  files, the info bar's detail panels and the system authorities in the
  version notice), what is new in 0.16 (another console, "Connect to all",
  links with one click, the highlighting rules, the question about a changed
  key, old SSH algorithms, file browsers coming back after a drop, files
  opened as root, **Type**, the notes, the window the way you left it, one
  question at a time, updating itself, the news of each version and the
  Christmas and New Year greeting), or opening from outside (on Windows, the
  pipe between windows, registering the schemes and the help without a
  console) been seen working there. Their automated tests do pass on all three
  systems, except those that need Unix servers. The built-in RDP is tested
  against a real Windows, but only with the CI's automated test (see "Built-in
  RDP"). Unlocking the vault with Touch ID is still experimental and has only
  been built; on macOS, in addition, `ssh://` links do not reach the
  application. The AWS, Azure, Google Cloud and Proxmox folders have only been
  tested with simulated answers from their tools.

## Tests

```bash
cargo test
```

```bash
cargo test --manifest-path reforzado/Cargo.toml --target-dir target
```

The second command runs the same tests (except those of the built-in RDP,
those of FTP, the version notice's certificate test and the update one) with
the "hardened SSH" edition, that is, against russh 0.65.4.

- Unit tests for the model and folder inheritance, vault, keys (also
  certificates and security keys), TOTP codes (RFC 6238 vectors, base32 and
  `otpauth://`), terminal (search, reset, working folder), session logging,
  triggers, shell marks (OSC 133) and command end, asciicast recordings
  (also hostile files), command history, themes, fonts, backgrounds, info
  bar, status dashboard (alerts, trend, sorting and filter), snippets
  (shortcuts and variables), broadcast, split view, importers, backup, links
  and highlighting rules (IP and MAC addresses, regular expressions and how
  long they take), Telnet, X11, X server (cursors, minimizing, XKB, XInput
  2, separate windows and random requests that must not bring it down),
  tunnels, VNC and RDP (also resizing, clipboard files against servers that
  lie, and sound). Also the tag search, views and the recent list,
  command-line links and arguments (with some 50 hostile inputs), tmux, the
  remote file editor (formats, indentation, highlighting with odd text,
  search, saving and conflicts), KeePass, unlocking with the system (with a
  test store), grouped outputs and their diff, scheduled checks, inventories
  (YAML, Ansible INI with its ranges and precedence, cloud and Proxmox
  adapters) and SFTP comparison and bookmarks. And from 0.10: what `bw`
  answers (also malformed, huge or deeply nested) and its real errors; OSC
  52, OSC 8 and OSC 133 with real byte streams (split byte by byte,
  oversized, with scrolling, scrollback and resizing, and recorded bash 5.2
  and zsh 5.9 sessions); sixel, kitty and iTerm2 images with the real bytes
  from chafa, img2sixel and timg (split, malformed, with giant headers,
  decompression bombs, `t=f` refused, erasing, scrolling, scrollback,
  alternate screen, limits and answers to DA1, `CSI 14/16/18 t` and
  XTSMGRAPHICS); workspaces (old, damaged or hostile files, `--workspace`
  and their merge in sync, and their windows with an egui harness); the
  hiding and format of the diagnostics report, and Telnet, VNC, RDP (X.224)
  and serial against fake servers; and FTP (Unix and Windows `LIST`
  listings, `MLSD`, multi-line replies, `PASV`/`EPSV` that never uses a
  foreign address, and names that cannot sneak in commands). And from 0.11:
  the tree (where things can be dropped, moving and reordering, color
  inheritance, the jump mark text with inherited or deleted jump hosts, the
  color when publishing a shared folder); the tab row (keeping in view,
  arrows, dragging next to the edge), the resize zones and the top bar when
  narrow, and the light theme's contrast; the key map (clashes, old or
  broken files, the right-hand Ctrl), copy and paste with and without a
  selection, and the double-click word boundaries (paths, IPs, URLs, Windows
  paths, wide characters, wrapped lines); the RDP keyboard layouts (each
  table, the XKB, GNOME, KDE, `localectl`, console, macOS and language
  formats, and text with AltGr and Shift) and file upload against IronRDP's
  server end (from 1 to 20 files of up to 50 MiB, data requested before the
  list, locks, cancelled paste, repeated names or names that do not fit in
  UTF-16); the keepalive and saved credentials (inheritance, changing and
  deleting, JSON, shared folders); the editor's text area against 600 random
  edits, grouped and capped undo, keys and mouse; the file browser's left
  pane with a simulated client; the version notice with a simulated clock
  (retries, querying while the application is open, a withdrawn version is
  forgotten, coming back from sleep, a clock that goes backwards, old and
  future `version.json` files); and parsing for the detail panels with real
  and hostile output from `ps`, `who`, `ip`, `ifconfig` and `mount`
  (impossible numbers, control characters, 5000 lines of 2000 characters). And
  from 0.12: the selection tied to its text (scrolling by itself up and down
  with its speed, text copied across the scrollback, new output and the wheel
  while dragging, scrollback trimming, clearing the screen, the alternate
  screen, `Shift+click`); the Option key, AltGr and Alt with the system as a
  parameter (macOS by default and as Meta, Windows and Linux), also in the
  remote desktop; the server info bar per host (own, folder's or general, old
  and new JSON, paths arriving synced or shared) and the warnings summary
  (order, "+N", trimming, the command that checks the disks run in `sh`); and
  reusing other hosts' passwords (what goes in the list, converting, copying,
  inheriting folders, failure when saving the tree, shared folders and sync);
  and the settings search (accents, case, start of word, synonyms, English and
  original, every section having its category and drawing a category not
  changing any setting). And from 0.14: the terminal's dimming (over the
  theme's background and over backgrounds set by the application, with
  `inverse` and inside a selection, that it never lowers the opacity and
  always reaches the minimum contrast) and the zoom notice; the browser's
  selection range with the sorted and filtered list, and the rectangle; the
  collection of errors and their trimming; the building of the sudo commands
  only from constants, against hostile names; which tunnel the status bar
  shows and the notices taking turns; the trimming to two warnings and "+N";
  the numeric fields' arrows actually moved in an egui context; which entries
  of the editor's menu are enabled; and the remote desktop's pointer, looking
  at what the interface asks the system for in each case. And from 0.16: the
  Christmas and New Year greeting (the dates and their edges, once a day, the
  cases in which it does not come up, that the key and the click that dismiss
  it do not reach what is behind, that nothing sticks out or overlaps from
  760×480 to 4K in both languages, and that the same moment always looks the
  same).
- `tests/auth_methods.rs`: password and keyboard-interactive against an
  in-process SSH server, and that a temporary connection does not send again
  the password that was corrected.
- `tests/ssh_integration.rs`: key with passphrase, host verification, shell
  and SFTP against a real `sshd`.
- `tests/changed_key.rs`: a real `sshd` that changes its key: cancelling
  leaves everything as it was, replacing changes only what belongs to it and
  connects, and the system's `ssh` gets in afterwards without complaint; none
  of the previous keys, whatever their type, is valid again; lines with
  several names, wildcards and hashes; jump hosts; two connections at once;
  another key while the question is open; a revoked key; a read-only file;
  reconnections and followed files, which do not ask; and closing the
  terminal with the question open.
- `tests/ssh_certificates.rs`: OpenSSH certificates, signed with
  `ssh-keygen -s`, against a real `sshd` that trusts an authority
  (`TrustedUserCAKeys`): Ed25519, ECDSA and RSA, key with passphrase,
  certificate in another path, expired, not yet valid, for another user,
  from another authority, a file that is not a certificate and a certificate
  loaded in the agent.
- `tests/totp_autofill.rs`: second factor against an in-process SSH server
  that rejects repeated codes: password and code together, key and code,
  password and then code, no secret, wrong secret, three failures and two
  connections in a row.
- `tests/pasted_key.rs`: private keys pasted into the vault against a real
  `sshd`: with a passphrase or without one they get in just as they do from
  their file, without asking for anything and without being written
  anywhere, and with the wrong passphrase they do not get in. Also a
  temporary connection, with the key only in memory, which leaves nothing in
  the vault, in the recent list or in the tree.
- `tests/temporary_connection.rs`: "⌛ Temporary connection" in "New
  session", with the form painted without a window and its buttons clicked:
  neither the tree, nor the vault, nor the recent list change; it comes out
  like a host saved in the chosen folder; it only carries the secret of the
  chosen method; the button is not there when editing; the row fits in both
  languages; and it connects to a real `sshd` with a pasted key.
- `tests/temporary_traces.rs`: nothing is left of a temporary connection, with
  the whole application without a window, a real `sshd` and a fake browser and
  `docker`: neither its browser profile, also when it was opened from its
  containers or on quitting, nor watched files. It has to be run as root.
- `tests/security_keys.rs`: FIDO2 keys through the agent against a real
  `sshd`, without hardware. One part uses a fake agent with a security key
  simulated in software (including the key that does not sign) and always
  runs; the other uses the real `ssh-agent` with `sk-dummy`, the test
  provider from the OpenSSH sources, and only runs if it is given in
  `GODREMOTE_SK_PROVIDER`.
- `tests/ssh_features.rs`: one and several chained jump hosts (three real
  `sshd`), `-L`/`-R`/`-D` tunnels and X11; Telnet against a real `telnetd`,
  direct and through two jump hosts.
- `tests/browser.rs`: the tunnelled browser end to end. It brings up a
  minimal HTTP server on `127.0.0.1` ("the server's web"), starts the SOCKS5
  proxy over a real `sshd` and launches a real Chromium headless with the
  flags the program builds: the server's page arrives through the tunnel,
  **without `--proxy-bypass-list=<-loopback>` it does not**, and with those
  same flags over the direct route it does (so the test cannot pass by
  accident if the browser failed to start). And that closing the window
  takes its tunnel with it. And that a link clicked in a terminal reaches
  the browser that is already open, with a stand-in program and with the
  real Chromium on a virtual screen (Xvfb).
- `tests/sftp_sudo.rs`: the browser's sudo mode against a real `sshd`, with
  a user who cannot even list root's folder: without sudo it fails, with
  sudo it lists, downloads, uploads, changes permissions, renames and
  deletes, and on turning it off it goes back to what the user can do. A
  file called `aqui-$(touch MARCA)-no` (with backticks, quotes, `;`,
  newlines and something that looks like an option) **runs nothing**: the
  mark is looked for in every folder it could have landed in. And the three
  error cases: no sudo rights, right password and wrong password. And that
  what counts is the permission for the `sftp-server`, not for other commands.
- `tests/sftp_root.rs`: editing, following and comparing as root against a
  real `sshd`, with sudo with and without a password: owner, permissions and
  attributes after saving, symbolic link, a drop with unsaved changes, wrong
  password, closing the browser, and the whole application without a window,
  with its marks and the tab that comes back stopped.
- `tests/sftp_outage.rs`: the file browser that loses its connection, with
  the whole application running without a window and an `sshd` and a vsftpd
  behind a relay that cuts connections: it goes back to its folders by
  itself (also with a server in each pane, from a terminal, with the vault
  locked and in a workspace), does not insist without a stored secret,
  uploads what was saved during the outage or asks if it has changed on the
  server, lets a cut upload be resumed and does not bring sudo mode back. It
  has to be run as root.
- `tests/tunnel_manager.rs`: tunnel manager against a real `sshd`: local,
  SOCKS through a jump host and remote, without a terminal; stopping and
  starting again, port in use, connection drop and server down.
- `tests/xserver_integration.rs`: the built-in X server against real X
  clients, namely the classic ones (`xterm`, `xclock`, `xeyes`, `xcalc`,
  `xlogo`, `xmessage`, `xev`…) and GTK 3, GTK 4 (`zenity` and
  `gtk4-widget-factory`), Qt 5, Tk, Motif and Java (Swing) applications:
  drawing, RENDER, shaped windows, RANDR, keyboard, mouse, pointer shape,
  clipboard, window manager (move, resize, maximize, minimize and come back,
  also a Qt 5 window that minimizes itself), separate windows (with `xterm`)
  and cookie authentication.
- `tests/agent_and_proxy.rs`: the remote host lists the local agent's keys
  only when forwarding is requested, the listing of what is loaded in the
  agent matches that of `ssh-add -l`, and SSH through an HTTP proxy with its
  exceptions, against a real `sshd`.
- `tests/sftp_features.rs`: permissions (also recursive and without
  following links), resuming uploads and downloads, conflicts, sync in its
  three modes with and without deletion, and that nothing leaves the chosen
  folders, against a real `sshd`.
- `tests/sftp_servers.rs`: copying from one server to another against two
  (or three) real `sshd`, over another tab's connection and connecting
  separately: a large file, a tree with spaces and UTF-8, cancelling and
  resuming, a read-only destination, attempts to leave the destination
  (`..`, backslash, a name that is not UTF-8, links) and folder comparison
  (also by contents with `sha256sum`, and an SFTP-only server where it is
  not possible).
- `tests/sftp_panes.rs`: the file browser with a server in each pane,
  against two real `sshd`: browsing the left pane and copying both ways a
  12 MB file and folders with subfolders, spaces and ñ; conflicts;
  cancelling and resuming with 48 MB. With vsftpd (full edition only), also
  SFTP→FTP, FTP→FTP and FTP→SFTP, with cancelling and resuming.
- `tests/sftp_drop.rs`: dragging several files from one server to another,
  with the file browser painted without a window and two real `sshd`:
  dropped on a folder in the other pane they end up inside it, and dropped
  on the empty space of the list, in the folder being viewed.
- `tests/sftp_follow_copies.rs`: following a file that grows against a real
  `sshd`, with the connection dropping halfway: no line is lost or repeated.
  Also a scheduled copy: it leaves the files where it should, the second
  time it copies nothing, and it only deletes what is left over if asked to.
- `tests/watch_file.rs`: watching a file against a real `sshd`: one notice
  per change and only one, even if the size and the date stay the same; the
  previous copy, to compare; the file that disappears and comes back; and a
  host that asks for a password that is not there does not leave the look
  hanging.
- `tests/sftp_bookmarks.rs`: SFTP bookmarks: they are stored with their
  host, read from old and foreign files (bounded), travel with sync (the
  local ones do not) and are published, sanitized, in shared folders.
- `tests/remote_edit.rs`: remote file editor against a real `sshd`: load,
  save and read back, owner and permissions, symbolic link, CRLF, BOM and
  final line break, rejecting what is not text or does not fit, changes on
  the server between loading and saving, a server that does not allow
  renaming, a folder without write permission, and a connection borrowed
  from another tab or its own.
- `tests/fleet.rs`: one command on several hosts against a real `sshd`:
  output, exit codes, parallel limit, timeout, cancellation and grouped
  outputs.
- `tests/view_fleet.rs`: "Run a command on its hosts" on a saved view,
  against a real `sshd`: it runs on the hosts that match the view, whatever
  folder they are in, and on no others.
- `tests/connect_all.rs`: "Connect to all" with the whole application, with
  no window and clicking on it, against fake hosts and a real `sshd`: four
  at a time, stopping, reusing open tabs, tiles and broadcast, a locked vault,
  eight hosts at once and that a half-typed password is not split between two
  questions. Linux only.
- `tests/dashboard.rs`: status dashboard against real `sshd` servers
  (several hosts, closed port, going down and coming back, connection limit,
  credentials, servers with no data, jump host).
- `tests/dashboard_checks.rs`: scheduled checks against real `sshd` servers:
  passing and failing, a notice after several failures and recovery, no
  repeated notices, time limit, conditions by text and by number, a host
  going down, not a single extra connection, taking turns with more hosts
  than connections, and no process left stuck on the server.
- `tests/containers.rs`: containers against a real `sshd` with simulated
  `docker`, `podman`, `kubectl` and `sudo` (they answer with output recorded
  from the real tools): lists, actions, `sudo -n`, shell and log inside the
  "container", the connection its links go out through, and hostile names
  that never get run.
- `tests/console.rs`: another console over an already open connection,
  against a real `sshd` whose logins are counted: a single one for both, the
  same folder (with spaces and accents), `MaxSessions 1`, closing the first
  one, a drop, the tunnels, graphical applications, the agent, tmux and from
  the file browser. And that the connection lasts for as long as anyone uses
  it, whoever opened it.
- `tests/tmux.rs`: tmux against a real `sshd`: listing sessions (also with
  hostile names), attaching or creating, going back to the same one after
  brutally cutting the connection, commands on connect (once when created,
  never when going back), switching session, duplicating and a server
  without tmux.
- `tests/terminal_tools.rs`: triggers, recording and history on a terminal
  connected to a real `sshd`: a command reaches the history and its output
  fires a notice, a trigger answers a question only once, what is typed
  without echo appears neither in the history nor in the `.cast`, the
  recording reproduces the screen and a long command with OSC 133 marks
  notifies with its exit code.
- `tests/terminal_drop.rs`: files dropped onto an SSH terminal's tab,
  against a real `sshd`: they go to the folder it is in, and so does a whole
  folder with a hostile name inside, which runs nothing; if it is not known
  which folder it is in, the home folder is offered and nothing is uploaded
  until you answer.
- `tests/terminal_root.rs`: **⬆ Become root** against a real `sshd`, with a
  throwaway user: without a password, with one, with a wrong one, cancelling
  and with no right to sudo. The password does not show in the terminal, and
  on leaving root the notice goes away. A password that comes too late is not
  typed into the shell.
- `tests/sync_devices.rs`: sync with two configuration folders over the same
  shared folder: nothing readable in it and convergence, conflicts that wait
  for an answer, simultaneous writes, a half-written, damaged or foreign file,
  a damaged file on one computer that does not empty the others, wrong
  password, missing folder, vault as a block and in conflict, password change
  and pruning of pre-sync backups.
- `tests/share_folders.rs`: publishing and subscribing to a folder of hosts:
  sanitizing hostile files, not overwriting other people's files,
  identifiers and own credentials, updates and coexistence with sync.
- `tests/tags_sync.rs`: tags, favorites and views between two configuration
  folders that sync; the recent list does not travel, the backup carries
  `vistas.json` and not `recientes.json`, and a damaged `vistas.json` is not
  propagated.
- `tests/keepass.rs`: credentials taken from a `.kdbx` database generated in
  the test, end to end: SSH with password and second factor against an
  in-process server, and VNC against `x11vnc`.
- `tests/bitwarden.rs`: credentials from a Bitwarden entry, end to end: SSH
  with password, user and TOTP (in base32 and as `otpauth://`) against an
  in-process server, and VNC against `x11vnc`. It always runs with a fake
  `bw` (unlocking, reading and locking; the master password only reaches
  `unlock` and never goes in the arguments; errors, time limit, oversized
  output, expired key and a race between locking and unlocking). Against a
  real Vaultwarden and `bw` only if its address is given in
  `GODREMOTE_VAULTWARDEN_URL` (over HTTPS, with registration open; `bw` and
  `node` are needed, and with your own certificate, `NODE_EXTRA_CA_CERTS`):
  it registers an account, logs in, creates the entries and checks that
  `bw lock` destroys the key.
- `tests/agent_path.rs`: the SSH agent path from the settings against a real
  `ssh-agent` and `sshd`, with `~` and a space in the path and
  `SSH_AUTH_SOCK` pointing to another agent: the one at the path is used to
  authenticate and is forwarded.
- `tests/keepalive.rs`: keepalive against a real `sshd` with short times: a
  session without traffic outlives a short `ClientAliveInterval` on the
  server (with its own keepalive and without it) and a rekey every second;
  a connection that stops answering (a TCP proxy that stops forwarding
  without closing anything) is considered lost after about `interval ×
  (max + 1)` seconds and reconnection retries it; with "0 unanswered" it is
  never considered lost; the shell closing because of `TMOUT` is explained;
  and the TCP keepalive is set on the Telnet, VNC, RDP and FTP sockets.
- `tests/old_algorithms.rs`: old SSH algorithms against a real `sshd` that
  only accepts the old ones: without permission there is no connection and
  it says why; with it, the terminal, SFTP, a followed file, a tunnel and a
  command on several hosts get in, also with that host as a jump host; with
  each added algorithm data goes both ways; a current server keeps
  negotiating current ones; a user's RSA key gets in where only `ssh-rsa` is
  understood; and the connection diagnostics report it. Also in the hardened
  edition, which does not have them and says so.
- `tests/credentials.rs`: saved vault credentials against a real `sshd`: a
  key's passphrase comes from a credential used by several hosts and a
  folder, changing it changes it for all of them, the user can come from it
  and what is typed after a failure is not offered for saving. And another
  host's password reused: turned into a credential, both hosts log in
  without asking; copied, it still works even if the other one changes;
  and what was converted reaches another synced computer the same way.
- `tests/terminal_osc.rs`: real bash and zsh with the snippets from "Moving
  between commands" read twice (exit codes, output of the last command and
  `$?` untouched); OSC 52 and OSC 8 through tmux over SSH against a real
  `sshd` (without `set-clipboard on` nothing arrives), OSC 52 over SSH
  without tmux and over Telnet against a `telnetd`, and that the read
  request is not answered.
- `tests/terminal_images.rs`: real `chafa` and `img2sixel`, and kitty and
  iTerm2 from `printf`, in a local bash and over SSH against a real `sshd`
  (it checks that the server gets the size in pixels); sixel forwarded by
  tmux 3.4, kitty through the tmux passthrough and sixel over Telnet.
  Whatever is missing (chafa, libsixel-bin, timg, tmux) is skipped.
- `tests/workspaces.rs`: workspaces between two configuration folders that
  sync and in the backup; and with the real application under Xvfb and an
  `sshd`: two tiled terminals are saved as a workspace, everything is
  closed and `--espacio`, handed to the open window, brings back both
  connected sessions and the tiled layout. A workspace that does not exist
  exits with 2.
- `tests/diagnostics.rs`: connection diagnostics against a real `sshd`:
  everything green (SSH and SFTP), a new key without saving it, closed port,
  a name that does not resolve, changed host key, wrong password and through
  a jump host; the report does not carry the password nor, when hiding,
  addresses, users or paths.
- `tests/diagnostics_ftp.rs`: FTP diagnostics against a real vsftpd
  (explicit FTPS with a new, saved, matching and changed certificate; wrong
  password with a single attempt; implicit FTPS; unencrypted with and
  without permission to send the password; anonymous; `AUTH TLS` refused
  without dropping to the clear; something that is not FTP; through an SSH
  jump host), and with the fake `bw`, that the SSH and FTP diagnostics and
  the FTP connection use the Bitwarden entry and that the report carries
  nothing of it.
- `tests/ftp_servers.rs`: the FTP browser against a real vsftpd that each
  test starts: explicit FTPS (with `require_ssl_reuse`) and implicit,
  unencrypted, anonymous, wrong password, changed certificate (with nobody
  waiting, cancelling and replacing it), refusing to drop to the clear and
  through an SSH jump host. It covers listing, uploading and downloading,
  resuming in both directions, folders, renaming, deleting, `chmod` (also
  recursive), syncing until "nothing to do", three uploads at once while
  browsing, and cancelling. It needs vsftpd and openssl and to run as root
  (it creates and deletes `/etc/pam.d/godremote-ftp-test` to check the
  password).
- `tests/os_unlock.rs`: unlocking the vault with the desktop keyring, for
  real: its own D-Bus bus with its `gnome-keyring-daemon` and `secret-tool`
  (turning on, opening, separate profiles, password change, forgetting, a
  locked or stopped keyring, no `secret-tool`, and that the password is not
  left in the clear in the keyring file).
- `tests/launch_instances.rs`: opening GodRemote from outside with the window
  already open, with two real processes under Xvfb: the second invocation
  hands over its targets and exits with 0, what is typed opens (the
  connection reaches a local port), a link waits for confirmation and Escape
  cancels it, and a hostile link exits with 2.
- `tests/startup.rs`: startup, with the real application under Xvfb. The
  version's news comes up once, in front of the reopened tabs but behind
  whatever the command line asks for or the startup workspace, and not at
  all on a new installation. Scheduled copies and watched files wait for the
  vault (with a test `sshd`: it needs root).
- `tests/main_window.rs`: the window opens the way it was left, with the
  real application under Xvfb: it is moved, resized, two folders are
  collapsed and it is closed, and in the next three launches it is the same,
  without moving a single point. Also maximized and back (with openbox;
  skipped without it), with a monitor that is gone, with a damaged file and
  with two GodRemotes at once.
- `tests/greeting.rs`: the greeting with the whole application and a local
  terminal that writes down what it receives: it comes up on opening, the
  key that dismisses it does not reach the shell and the next one does, it
  can be asked for again in the palette, and it does not come up a second
  time or when opening with a target. Linux only.
- `tests/keyboard.rs`: the keyboard goes where it is expected, with the whole
  application without a window and real local terminals: after clicking in a
  bar it goes back to the terminal, what is opened from the palette keeps it,
  and a tab in its own window does the same as the others. Linux only.
- `tests/presentation.rs`: presentation mode in the whole application, without
  a window and with all the data full of "zzSECRETO…" names: every window is
  opened, the mouse hovers over everything and none of them is seen, in
  Spanish or in English; and saving a form keeps the real names. It does not
  run on Windows.
- `tests/inventory.rs`: inventory folders with fake tools on the PATH
  (`aws`, `az`, `gcloud`, `ansible-inventory`) that return JSON recorded in
  the real format: creating and filling, options as separate arguments,
  stable identity, hosts that disappear, expired session, missing tool,
  output that is not JSON, limits, sync and rejected publication. If it is
  installed, the sample inventories are compared with what
  `ansible-inventory --list` gives.
- `tests/inventory_proxmox.rs`: a Proxmox folder against a real `sshd`
  acting as a node, with a fake `pvesh`: address through the guest agent and
  through containers, stopped machine, template, node down and a node
  without `pvesh`.
- `tests/xserver_ssh.rs`: end to end: an application launched over SSH with
  X11 forwarding (against a real `sshd`) ends up drawn in the built-in X
  server; resizing, stopping and restarting.
- `tests/monitor_integration.rs`: info bar against a real `sshd` (data
  consistent with the machine's own, and the query stops running on the
  server when it is closed). And the detail panels: each one receives its
  data over the real connection, when switching from one to another or
  closing it its query disappears from the server (only that `sshd`'s
  processes count), and without a connection the panel says so instead of
  waiting. With two `sshd`s, a host's own path is only queried on its
  server, changing it restarts only that query, and a full ext4 mounted on
  a loop device shows up as a warning even though it is not in the list.
- `tests/vnc_integration.rs`: VNC client against `x11vnc`, direct and
  through an SSH jump host; and typing a text at its own pace with the US
  keyboard, with the Spanish one and with a server that only presses the
  keys it has.
- `tests/rdp_integration.rs`: built-in RDP client against
  `freerdp-shadow-cli3` (NLA and TLS only, certificate trust and its change,
  passwords, mouse and keyboard with the US layout set, a session with sound
  turned on; direct and through an SSH jump host). It also types a text at
  its own pace, stops it halfway and checks that accented letters arrive as
  Unicode. With `setxkbmap`, also a connection with the Spanish layout
  against the X display set to Spanish: `@ # | \ [ ] { }`, the shifted
  symbols and ñ reach the `xterm` as they are.
- `tests/rdp_windows.rs`: built-in RDP client against a real Windows (in the
  CI, the Remote Desktop of the Windows Server itself): NLA, certificate,
  desktop, mouse and keyboard, resizing without reconnecting, wrong and then
  right password, a session with sound and a clean close; in addition, as
  extras that only warn (unless `GODREMOTE_RDP_WINDOWS_ESTRICTO=1`), the
  text clipboard, non-ASCII text, files in both directions (with five
  upload rounds pasted in the remote File Explorer: one file, five with an
  empty one, ñ and spaces, one of 20 MiB, twenty in a row and the five
  again), odd sizes, a 440 Hz tone, the Spanish keyboard (what goes with
  AltGr and ñ), **Type** with accents, ñ and €, and that Ctrl+Alt+Del opens
  the security screen. It only runs if it is given the credentials in
  `GODREMOTE_RDP_WINDOWS_USER` and `GODREMOTE_RDP_WINDOWS_PASSWORD`.
- `tests/update_check.rs`: the new version notice also trusts the system's
  authorities: a local TLS server plays github.com with a certificate from
  an authority of its own that is only in the simulated "system" store
  (`SSL_CERT_FILE`). Without it, it fails with the unknown-authority
  reason; with it, it gives the version. Also a certificate for another
  name and a closed port. Full edition only; it needs `openssl`.
- `tests/updater.rs`: the update, with real programs and packages signed
  with a test key. On all three systems a program is replaced while it is
  open, it opens again, the previous one comes back if the new one closes on
  startup, and nothing changes if the package is not the signed one. On
  Windows it also waits for the last window; on macOS the application comes
  from a disk image; and on Linux GodRemote finds a new version on a local
  "GitHub", downloads it and installs it on closing. Full edition only; it
  needs `rustc` and, on Linux, `Xvfb`, `xdotool` and `openssl`.
- `tests/publicacion.rs`: the scripts a version is published with
  (`empaquetado/`), actually run. The packages `empaquetar.sh` makes are the
  ones `actualizacion.json` lists; the signature is valid for the
  application however the key was pasted; and a key that will not do says
  why and leaves no signature. Linux only; it needs `jq`, `ssh-keygen` and
  `dpkg-deb`.

The tests against real servers skip themselves if the required program is
missing (`sshd`, `telnetd`, `socat`, `Xvfb`, `x11vnc`, `tmux`, `xdotool`,
`secret-tool`, `ssh-agent`, `zsh`, `vsftpd`, `openssl`, `setxkbmap`…) or if
they are not run as root.

## Structure

```
src/
  model.rs        tree of folders and sessions
  tree_look.rs    tree: drag and drop, inherited colors and protocol and
                  jump-host marks (the drawing, in ui/tree_look_view.rs)
  tags.rs         tags and the host search (#tag, notes), the same in the
                  tree and in the drop-downs (ui/host_combo.rs)
  views.rs        saved views of the tree
  recents.rs      recent connections
  temporary.rs    temporary connections: hosts used without saving them
  inventory/      inventory folders: Ansible, AWS, Azure, Google Cloud and
                  Proxmox
  launch/         opening from outside: command line, links, registering
                  the schemes and a single window
  vault.rs        encrypted vault
  credentials.rs  saved vault credentials, used by several hosts;
                  credentials/reuse.rs, reusing the passwords already saved
                  for other hosts
  os_unlock/      unlocking the vault with the system (desktop keyring,
                  Windows Hello, Touch ID)
  keepass.rs      credentials read from KeePass databases (.kdbx)
  bitwarden.rs    credentials read from Bitwarden with its bw tool
  keys.rs         SSH keys and certificates
  totp.rs         TOTP codes for the second factor
  ssh.rs          connection, jump hosts, authentication and shell
  ssh/greeting_limit.rs  the time limit of the SSH greeting: a server that
                  accepts the connection and says nothing
  console.rs      another console over an open connection, and its folder
  known_hosts.rs  servers' keys: reading known_hosts the way ssh does and
                  changing only one server's
  changed_key.rs  a server whose key or certificate has changed: who gets
                  asked (the window, in ui/changed_key_view.rs)
  keepalive.rs    connection keepalive (the SSH one and the TCP one)
  old_algorithms.rs  old SSH algorithms: what is added with permission, what
                  a server offers and which ones a connection uses
  agent.rs        SSH agent (OpenSSH, Pageant or the one at the path in the
                  settings) and its forwarding
  tunnels.rs      port forwarding and SOCKS5
  browser.rs      tunnelled browser: finding it, its flags, its profile and
                  the SOCKS5 proxy over the host's connection
  links.rs        which way each address in a terminal opens (the click, in
                  terminal/links.rs; what serves it, ui/links_view.rs)
  sftp/sudo.rs    opening another sftp-server as root over the same
                  connection
  sftp/root.rs    the root session used to open files outside the browser
  sftp/attributes.rs  SELinux, ACLs and extended attributes when saving as
                  root
  tunnel_manager.rs  saved tunnels, with their own connection
  x11.rs          X11 forwarding
  xserver/        own X server (protocol, drawing, fonts, windows,
                  cursors, XKB, XInput 2 and separate windows)
  xhost.rs        on-demand startup of the built-in X server
  sftp.rs         SFTP client and transfers
  sftp/           copying between servers (also FTP), comparing folders and
                  files (filediff.rs), bookmarks, following a file
                  (follow.rs), scheduled copies (schedule.rs), watched files
                  (watch.rs), noticing that the connection has dropped
                  (link.rs), files open in this computer's editor (edit.rs)
                  and the trait shared by SFTP and FTP (RemoteFs)
  ftp.rs          FTP and FTPS client (full edition only)
  ftp/            FTP connection, TLS, passive mode, listings and replies
  remote_edit.rs  remote file editor: loading and saving over SFTP (the tab
                  is in ui/text_editor.rs)
  telnet.rs       Telnet client
  serial.rs       serial port console
  wol.rs          Wake-on-LAN: powering on a host and waiting for it to start
                  (in the interface, ui/wol_view.rs)
  desktop.rs      common interface of the remote desktops
  desktop/        clipboard files and typing a text at its own pace
  vnc.rs          VNC client
  rdp_client.rs   built-in RDP client
  rdp_client/     live resizing, clipboard files and sound of the built-in
                  RDP
  rdp.rs          launcher for the external RDP client
  rdp/            keyboard layouts of the built-in RDP: detection and
                  tables
  trust.rs        trust in TLS certificates
  terminal.rs     terminal emulator and local shell
  terminal/       sequences intercepted before vt100: server clipboard
                  (OSC 52), OSC 8 links, commands (OSC 133) and images
                  (sixel, kitty, iTerm2); the copy and paste keys,
                  selecting by words and lines, and the selection tied to
                  its text that scrolls the scrollback (selection.rs)
  tmux.rs         tmux sessions when connecting and reconnecting
  containers.rs   a host's containers (Docker, Podman, Kubernetes)
  theme.rs        themes and settings
  fonts.rs        system fonts
  backdrop.rs     terminal background (text, ASCII, image)
  monitor.rs      server status query
  monitor/        detail of each value on the bar (commands and parsing),
                  the settings of each host or folder (hosts.rs) and the
                  warnings summary (alerts.rs)
  dashboard.rs    status dashboard: persistent connections, alerts and trend
  checks.rs       scheduled checks in the status dashboard
  session_log.rs  session logging to files
  cast.rs         session recording and playback (asciicast)
  highlight.rs    terminal links and highlighting rules
  highlight/      IP and MAC addresses, and regular expressions with their
                  limits
  triggers.rs     triggers: rules on the terminal output
  shell_marks.rs  shell state (OSC 133) and end of commands
  cmd_history.rs  command history per host
  macros.rs       terminal snippets, shortcuts and variables
  keymap.rs       the application's and the terminal's keyboard shortcuts,
                  which can be changed; keymap/alt.rs, Alt, AltGr and the
                  macOS Option key
  menu_layout.rs  layout of the top bar (order, groups, hidden items)
  palette.rs      command palette search
  fleet.rs        one command on several hosts at once
  fleet_groups.rs identical outputs grouped and their differences
  connect_all.rs  connect to all: which hosts, four at a time and what is
                  said at the end (the window is in ui/connect_all_view.rs)
  workspaces.rs   workspaces: named sets of tabs
  activity.rs     registry of what is running in the background, for the
                  activity panel (the window is in ui/activity_view.rs)
  greeting.rs     Christmas and New Year greeting: its dates and the last day
                  it came up (how it looks, in ui/greeting_view.rs and
                  ui/greeting_view/)
  system_notice.rs  desktop notifications: what is told and when; in
                  system_notice/, how each system shows them
  diagnostics.rs  step-by-step connection diagnostics and its report
  diagnostics/    network, per-protocol probes and hiding in the report
  crash.rs        crash report, when GodRemote closes by itself (the notice
                  and the window, in ui/crash_view.rs)
  mask.rs         hiding names, users and addresses: the interface's
                  presentation mode and the report's hiding
  shells.rs       available local shells
  proxy.rs        outbound HTTP and SOCKS5 proxy
  net_profile.rs  network profiles: each place's proxy, jump hosts and agent,
                  and recognizing where the machine is (the window is in
                  ui/net_profile_view.rs)
  import.rs       import from OpenSSH, PuTTY and MobaXterm
  backup.rs       configuration backup
  paths.rs        where each file of the data folder is
  damaged.rs      damaged data files: they are set aside before being written
                  over, and you are told once
  sync.rs         encrypted sync of the configuration between computers
  share.rs        published and followed folders of hosts
  i18n.rs         interface language; i18n/en/ holds the English tables
  update_check.rs new-version notice
  update_check/   the system's certificate authorities for the notice and
                  the download
  updater.rs      download, check and install the new version (its parts are
                  in updater/; the window, in ui/updater_view.rs)
  running.rs      the mutex that tells the Windows installer that GodRemote
                  is open
  whats_new.rs    what's new in each version: its text (docs/novedades/) and
                  which ones have been seen
  whats_new/      how that text is written and read (the tab is in
                  ui/whats_new_view.rs)
  system_theme.rs light or dark mode of the system
  render.rs       what the window is rendered with (DirectX or OpenGL)
  ui/             interface (egui); among the 0.11 additions, titlebar.rs
                  and tab_strip.rs (integrated title bar and tab row),
                  keymap_view.rs (shortcuts), credentials_view.rs,
                  sftp_view/panes.rs (another server on the left;
                  sftp_view/copy.rs is gone), text_editor/area.rs (the
                  editor's text area), server_bar/panels.rs (detail
                  panels), update_view.rs and about_view.rs ("About",
                  drawn inside the settings since 0.12),
                  detach.rs (tabs in their own windows), menu_bar.rs and
                  menu_editor.rs (the top bar and its editor); and from
                  0.12, settings_view/ (categories, search and sections of
                  the settings), option_key_view.rs (Option key),
                  server_bar/hosts.rs and summary.rs (bar per host and
                  warnings summary) and credentials_view/reuse.rs (reusing
                  other hosts' passwords); and from 0.13, browser_view.rs
                  (the tunnelled browser and its settings); and from 0.14,
                  status_bar.rs (the bottom bar's tunnel and notices),
                  number.rs (numbers with arrows) and terminal/dim.rs and
                  notice.rs (dim text and the zoom notice); and from 0.16,
                  console_view.rs (another console on the same host),
                  notes_view.rs (a host's notes in view), main_window.rs
                  (the window opens the way it was left),
                  sftp_view/here.rs ("Open terminal here" and "Copy the
                  path"), sftp_outage.rs, sftp_view/outage.rs and
                  sftp_view/edited.rs (the drop, the way back and what is
                  edited outside), root_files.rs (the "as root" mark and where
                  the permission comes from), old_algorithms_view.rs (the
                  checkbox for the old SSH algorithms and what the tab that
                  needs them offers), highlight_view.rs (the highlighting
                  rules), desktop_view/header.rs (a desktop's header, which
                  does not widen the tab), desktop_view/typing.rs and
                  type_password.rs ("Type"), modal.rs (one question at a time,
                  and each key for only one), refocus.rs (the keyboard goes
                  back to the tab after clicking in a bar), paste_relay.rs
                  (pasting in the windows that are not the main one),
                  refused.rs (what a server has rejected is not sent to it
                  again on its own), settings_save.rs (when the settings are
                  saved) and startup.rs (in what order everything comes up on
                  opening)
```

## Privacy

GodRemote does not collect or send usage data, and has no telemetry or
advertising. It only connects to the hosts you tell it to; the configuration
and the credentials stay on your computer (and, if you turn sync on, in the
folder you choose, encrypted).

If you use the **tunnelled browser**, everything that browser does goes out
through the chosen server and is seen by that server, including the
browser's own queries (version checks, its vendor's services…). Its profile
keeps that server's cookies and sessions until you delete it; a temporary
connection's is deleted when the connection is closed.

If GodRemote closes by itself it leaves a **crash report** in `informes/` in
the data directory (date, version, system, message and the crash's
backtrace). **That report is not sent anywhere**: it stays on your computer
until you delete it, and the window that shows it says so. It carries only
what is needed to understand the crash —the message is trimmed and personal
paths are replaced with `~`— but a crash message can carry data of yours:
look at it before copying it to ask for help. The last 10 are kept.

For each **watched file**, a copy of what was last read is kept in
`vigilados/` (up to 4 MB), so what changed can be shown. It is the content of
a file on your server, so it is written for your user only, it is not synced,
it does not travel in shared folders and it does not go into the backup; when
you stop watching the file it is deleted.

**Desktop notifications** are handed to the desktop, which usually keeps them
in its history: that is why they carry only the name (of the tab, the host,
the watched file or the scheduled copy) and what happened, never passwords,
commands or what the terminal shows (the detail of a check, which can carry
a line of its output, does not go out either). They are switched off under
**⚙ Settings → General → System notices**.

The only thing it does on its own is **keep itself up to date**: at most
once a day (on startup or while the program is open; if it fails, it is
retried after 15 minutes, after an hour and then every 6 hours), it asks
`github.com` which is the latest published version. If there is a newer one,
it downloads it from the project's page on GitHub (`github.com` and
`githubusercontent.com`), checks the signature of whoever publishes
GodRemote and installs it when you close it. It does not send any data of
yours. The certificate is checked against Mozilla's authorities and against
the system's. Each thing is turned off with its own checkbox in **⚙ Settings
→ General → Updates**: without the download, it only tells you; without the
notice, it does neither. The Windows installer explains it before
installing, and the hardened SSH edition does none of this. Those requests
are received by GitHub, which applies its own
[privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## Unsigned executables

The executables are **not signed** with a developer certificate, and there
are no plans to do so for now. All of them are built by the public
continuous integration (GitHub Actions) from the code in this repository,
with the recipe in `.github/workflows/ci.yml` and `empaquetado/`.

- **Windows**: the first time, SmartScreen says it protected your PC.
  Click **More info** and then **Run anyway**.
- **macOS**: the application only carries an "ad hoc" signature, with no
  identity (without it an Apple Silicon Mac will not run it), and
  Gatekeeper will not open it the first time. Try once, go to **System
  Settings → Privacy & Security** and click **Open Anyway**; on versions
  before macOS 15, right-clicking the application → **Open** is enough.
  Unlocking the vault with Touch ID is still experimental (see
  [Unlocking the vault with this computer](#unlocking-the-vault-with-this-computer)).
- **Linux**: there is no warning.

To check that a download is complete, compare its checksum with the one in
`SHA256SUMS.txt`:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

On macOS, `shasum -a 256 <file>`; on Windows (PowerShell),
`Get-FileHash <file>`. The checksums come from the same page as the
executables: they detect a damaged download, but they do not prove whose it
is.

For that, since 0.16 every version comes with `actualizacion.json`, with the
size and checksum of each package, and its signature,
`actualizacion.json.sig`. This is what GodRemote checks when it
[updates itself](#updating-itself), and it can be done by hand with OpenSSH
and the [`claves-actualizacion.pub`](empaquetado/claves-actualizacion.pub)
file in this repository:

```bash
sed -n 's/^ssh-ed25519 /godremote &/p' claves-actualizacion.pub > firmantes
ssh-keygen -Y verify -f firmantes -I godremote -n godremote-actualizacion \
  -s actualizacion.json.sig < actualizacion.json
```

If it answers `Good "godremote-actualizacion" signature`, the file comes
from whoever publishes GodRemote, and each package's checksum has to be the
one it says there.

## License

Copyright © 2026 marc-mora.

GodRemote is free software: you can redistribute it and/or modify it under
the terms of the **GNU General Public License, version 3 or (at your
option) any later version** (`GPL-3.0-or-later`), as published by the Free
Software Foundation. It is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY. The full text is in [`LICENSE`](LICENSE) and ships
inside every package.

Versions 0.7.0 and 0.8.0 were published declaring the MIT license; the GPL
applies to what is published afterwards. The third-party libraries it is
built with keep their own licenses (MIT, Apache 2.0, BSD, ISC, MPL 2.0 and
similar, all compatible with GPL version 3).
