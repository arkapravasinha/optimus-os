<div align="center">

# Optimus OS

**The open-source, AI-native operating system for the Raspberry Pi 4.**<br>
Say what you want. AI agents work the settings, the apps and the browser. You approve what matters.

[![Tests](https://github.com/arkapravasinha/optimus-os/actions/workflows/test.yml/badge.svg)](https://github.com/arkapravasinha/optimus-os/actions/workflows/test.yml)
[![Release](https://img.shields.io/github/v/release/arkapravasinha/optimus-os)](https://github.com/arkapravasinha/optimus-os/releases/latest)
[![Licence: GPL v3](https://img.shields.io/badge/licence-GPL%20v3-blue)](LICENSE)

[![Preview of the introduction video: Optimus OS changes settings, fills a calendar and reads a web page by request](docs/media/optimus-demo.gif)](docs/media/optimus-demo.mp4)

**[▶ Watch the introduction (2 and a half minutes)](docs/media/optimus-demo.mp4)**<br>
<sub>Real requests, answered by a model running locally. Some waits are shortened, and marked where they are.</sub>

[Try it](#try-it-on-windows-mac-or-linux) · [Put it on a Pi](#put-it-on-a-raspberry-pi-4) · [What it does](#what-it-does) · [Safety](#how-it-stays-safe) · [Questions](#questions)

</div>

Optimus OS is an operating system, not an app on top of one. The Pi starts straight into it, with its own desktop, dock, lock screen, settings, app store, calendar and task manager. The difference is that an AI agent can operate all of it, using the model you choose: Claude, OpenAI, Gemini, an AI gateway, or a model on your own computer through Ollama.

> **Early version (0.1).** Made for tinkering, not for your only computer. See [what is not tested yet](#not-tested-yet).

## Try it on Windows, Mac or Linux

You don't need a Raspberry Pi. Optimus OS runs in your web browser, inside Docker. You need about 4 GB of free disk space.

### Windows 10 or 11

1. Install [Docker Desktop](https://www.docker.com/products/docker-desktop/), or run `winget install Docker.DockerDesktop` in PowerShell. Restart Windows if it asks you to.
2. Open Docker Desktop and wait until it says that the engine is running.
3. Open **PowerShell** from the Start menu and run:

   ```powershell
   irm https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.ps1 | iex
   ```

### Mac

1. Install [Docker Desktop](https://www.docker.com/products/docker-desktop/), for Apple silicon or Intel. With Homebrew: `brew install --cask docker`.
2. Open Docker and wait until it says that the engine is running.
3. Open **Terminal** and run:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh
   ```

### Linux

1. Install [Docker Engine](https://docs.docker.com/engine/install/) with its Compose plugin, and [allow your account to use it](https://docs.docker.com/engine/install/linux-postinstall/).
2. In a terminal, run:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh
   ```

### Then, on every computer

Your browser opens <http://localhost:6080>. Only your computer can reach that page.

1. Choose a password for this copy, or "Not now".
2. Choose "Set up a model", then a service and its API key. Or pick "On your network" to use [Ollama](https://ollama.com) on the same computer, without a key. On Linux, Ollama must also accept connections from Docker (`OLLAMA_HOST=0.0.0.0`, behind a firewall).
3. Ask for something: "Lunch with Maya tomorrow at 1, remind me an hour before."

This version has no sound, microphone, Wi-Fi or Bluetooth. Its container gets extra rights, because the browser and the shell tool build their own sandboxes inside it.

<details>
<summary><b>Stop, update or uninstall</b></summary>

To start it again or to **update**, run the installation line again.

On a **Mac or Linux**:

```bash
# Stop. Your settings and files are kept
curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh -s -- stop
```

```bash
# Uninstall. Your settings and files are kept
curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh -s -- uninstall
```

```bash
# Uninstall and erase everything you made in it
curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh -s -- uninstall --erase
```

On **Windows**, choose what to do in the first line, then run the second. The choices are `stop`, `uninstall` (keeps your settings and files) and `erase` (removes them too):

```powershell
$env:OPTIMUS_COMMAND = 'stop'
irm https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.ps1 | iex
```

</details>

<details>
<summary><b>If something goes wrong</b></summary>

| Message | What to do |
|---|---|
| Docker is missing, or not running | Install or open Docker Desktop, wait until its engine runs, then run the line again |
| It did not start, or did not answer | Another program may use port 6080. Choose another one. Mac or Linux: put `export PORT=6090` on a line before the command. Windows: `$env:PORT = '6090'` |
| Could not download | Check the internet connection. Company networks sometimes block `ghcr.io` or `github.com` |

Still stuck? [Open an issue](https://github.com/arkapravasinha/optimus-os/issues/new) with the message you see.

</details>

## Put it on a Raspberry Pi 4

You need a Raspberry Pi 4 with 2 GB of memory or more, and a card of 8 GB or more.

### On a fresh card

This erases the card.

1. Download **`optimus-os.img.xz`** from the [latest release](https://github.com/arkapravasinha/optimus-os/releases/latest) (about 600 MB).
2. Open [Raspberry Pi Imager](https://www.raspberrypi.com/software/) (Windows, Mac or Linux). Choose your Pi, then "Use custom" and the file you downloaded, then your card. Say no to customisation. You don't need to unpack the file.
3. When it is done, take the card out and put it in again. Open the volume named **`OPTIMUS`** and fill in **`optimus-setup.txt`** with any text editor: Wi-Fi name, password and country.
4. Put the card in the Pi and switch it on. Choose a password on its screen.
5. Open Settings, Models and choose a service, or Ollama on your network.

### On an existing Raspberry Pi OS Lite

For the 64-bit version based on Debian 13. Your files stay, and your account keeps its password. On the Pi, run:

```bash
curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh -s -- pi
```

When it is finished, restart with `sudo reboot`.

### Without a monitor

On a fresh card, also fill in `ssh_key` in `optimus-setup.txt` with your public SSH key; the account is called `optimus`. Then, on a Mac, download this repository and run `./connect.command optimus@address`, with the Pi's address in your network, to see its screen. It goes through SSH and opens no other network port. `./local-model.command optimus@address` lets the Pi use the models in Ollama on that Mac.

## What it does

| You say | What happens |
|---|---|
| "Dark style, sound at 30 percent, and a tea timer" | The system changes. Common commands like these don't wait for a model |
| "Look at the menu on this page and put a nut-free dish in my lunch notes" | Browser, memory and calendar work together |
| "Install VLC, open it and set its volume to 40" | Installs from Debian, then works the app by the names of its own controls |
| "Every weekday at 8, tell me what is in my calendar" | A schedule runs by itself and posts to Home |
| "Compare these three microphones, one agent each" | Helper agents work side by side, each with its own chat and browser tab |

- **Apps by name, not by screenshot.** Optimus reads the buttons, menus and fields of ordinary Linux apps through the accessibility interface. That is quicker than looking at pictures and works with models that cannot see. In tests it worked 41 apps this way, among them LibreOffice, GIMP and VLC. Games, Kodi, Thonny, Stellarium and GCompris draw everything themselves and still need pictures.
- **Any model.** Anthropic, OpenAI, Google Gemini, OpenRouter, Vercel AI Gateway, Groq, Mistral, Ollama, or any address that speaks the OpenAI format.
- **Connectors.** Add services that offer an MCP address.
- **Memory you can see.** Read, delete or switch off what it remembers. Passwords and card numbers are refused.
- **Voice.** Press the microphone or say "hey Optimus". Simple commands are understood on the device.
- **Music.** Your own files, or Spotify Premium.
- **Small.** Written in Rust. The whole system uses about 190 MB of memory on a Pi 4 and is ready about 10 seconds after power-on.
- **Command line.** `optimus "what is using the most memory"`. Run `optimus` alone for all commands.

The Pi 4 has no speaker of its own: use its headphone jack, HDMI or a Bluetooth speaker.

## How it stays safe

An AI that can operate a computer needs limits that don't depend on the AI behaving well.

- **You approve what matters.** In the normal mode it asks before spending, sending, deleting or loosening security. Allow once, for this chat, or say no. No answer means no.
- **What it has read limits what it may do.** After reading a web page, changes need your OK. After reading private files, going to the web needs your OK. This holds even if a page contains hidden instructions.
- **It cannot approve itself.** The AI cannot click its own approval panel, unlock the screen or change the password.
- **A closed-in browser.** It cannot reach your home network, stops at bad certificates and leaves password and card fields to you.
- **Everything is logged**, with who approved it. Many changes can be undone.

There is also an "Everything" mode that asks nothing for an hour. Use it with care. The limits, and the known gaps, are described in the [design](docs/DESIGN.md). Found a hole? Please [report it privately](https://github.com/arkapravasinha/optimus-os/security/advisories/new).

## Not tested yet

- Cloud models with a real key, a real microphone and speech service, a real Spotify account, and pairing a Bluetooth device.
- Any Raspberry Pi other than the 4.
- There is one user, and the card is not encrypted: someone who takes the card can read it, including saved API keys.
- Connectors that only offer browser sign-in (OAuth) don't work. The calendar doesn't sync with Google or Apple.

## Questions

**What is an AI-native or agentic operating system?** One where asking is a normal way to use the computer, and the system gives AI agents proper controls, permissions and a log, instead of an assistant that only talks.

**Does it work offline?** Common commands do, and so does everything else if your model runs on your own network. On the Pi 4 itself, models are too slow to be useful, so run them on another computer or use a cloud service.

**Where does my data go?** To the model you choose, and nowhere else unless you ask for it. With Ollama it stays in your home.

**Can I use my own apps?** Yes. The store searches all of Debian, and you can use every app by hand as usual.

## Build it yourself

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for building and testing, and [docs/DESIGN.md](docs/DESIGN.md) for how it works. Bug reports and pull requests are welcome.

## Licence

[GPL v3](LICENSE). The interface uses [Slint](https://slint.dev) under the same licence. The card image also contains Debian and Raspberry Pi packages under their own licences. Raspberry Pi is a trademark of Raspberry Pi Ltd; this project is not affiliated with them.
