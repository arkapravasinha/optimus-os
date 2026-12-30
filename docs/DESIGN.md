# Optimus OS: design

Date: 2026-12-29, revised 2026-12-30 to match what was built.

## 1. Intent

A Raspberry Pi you run by saying what you want. AI operates the settings, the apps, the browser and the sound. You give goals, see what happens, and approve what matters. It is an operating system, not an app: the Pi starts into it, and it provides the desktop, dock, launcher, windows and settings.

**It has failed if** it feels like a chat window on a desktop, waits for the cloud to change the volume, claims something worked when it did not, or lets a web page give it orders.

## 2. What the owner asked for

| Asked | Status |
|---|---|
| AI controls everything: settings, apps, microphone | Built. On the real Pi, sound reaches the headphone jack, and Wi-Fi status and Bluetooth scanning work |
| Secure browser the AI fully controls | Built and attack-tested |
| Control plane with approvals | Built |
| Main chat, side chats, feed, connectors | Built |
| Several agents at once | Built |
| Schedules (cron) | Built |
| Screen over VNC | Built |
| Very fast, small in memory | Measured in a container only |
| Any cloud model or gateway, set up on the screen | Built. Used on the Pi with a local model. Not yet tried with a real key |
| Answers appear word by word | Built |
| Task manager | Built |
| A full OS | Installer and card image. The image starts in an emulated Pi 4; and on the real Pi 4 |
| Voice in and out | Built and tested with recordings. Not yet with a real microphone, speaker or speech service |
| Memory of the owner and past conversations | Built |
| Install, remove and operate apps | Built. 44 apps were tried; see section 9 |
| Music player | Built, for your own files and Spotify. "Shopify" was taken to mean Spotify. Tested against a stand-in, not yet with a real account |
| Certificates and secure connections | Built and tested with a real three-level chain and seven kinds of wrong certificate |
| Unit tests, whole-system tests, evaluation | Built; see section 12 |
| Calendar with reminders | Built. Local only; no sync with other calendars |
| Allow for this chat, allow everything | Built |
| Try it without a Pi | Built: a container shown in the web browser |
| Everyday system features | Built: Wi-Fi, Bluetooth, display, do not disturb, lock, clipboard, screenshots, updates, power |

## 3. Shape

Raspberry Pi 4, 2 GB. Debian 13 with the Raspberry Pi kernel. Everything of ours is Rust.

| Part | Job | Runs as |
|---|---|---|
| `optimusd` | Chats, agents, schedules, connectors, control plane, tools, browser control | the owner's account |
| `optimus-shell` | The screen, drawn with Slint | the owner's account |
| `optimus` | Command line | the owner's account |
| `optimus-priv` | A fixed list of administrator actions. Cannot run arbitrary commands | root |

labwc shows the windows and wayvnc shares the screen, behind a small relay (`core/src/screen.rs`) that signs a Mac in the only way macOS 27 offers an unknown screen. The parts talk over a private Unix socket and systemd restarts any that stop.

## 4. The screen

A desktop with a wallpaper, a panel on the left and a dock at the bottom. The panel holds the main chat and the control plane. Apps open beside it and above the dock, so both stay in view.

| Page | Contents |
|---|---|
| Home | Clock, results from agents and schedules, who is working, what is coming up |
| Chats | Side chats and agents. Each has its own memory and browser tab |
| Apps | Installed apps, and a store: 40 picked apps plus search through all of Debian |
| Activity | Processor and memory over the last two minutes, and every program grouped by app, with End |
| Settings | Models, voice, memory, network, sound, display, schedules, connectors, system |

**The chat.** The owner's words sit in bubbles on the right and answers are plain text on the left. What Optimus did is folded into one line, such as "3 steps", that opens on a click. Moving dots show that it is thinking. An answer can be copied or read aloud. The text box grows, takes several lines, and turns into a sound meter while listening. An empty chat offers three things to try.

**Look.** Water and stone, taken from the wallpaper, in a light and a dark style. Yellow means one thing: Optimus is waiting for you. The typeface is Manrope.

The pattern of a feed, side chats beside a main chat, connectors and agents that report back follows public descriptions of Meta's Muse. Its actual screens were not seen.

## 5. Control plane

- **Auto** acts alone and asks before spending, sending, deleting or loosening security. **Ask me** asks before every change. **Locked** only looks. **Everything** asks nothing. It is confirmed on the screen, ends after an hour or a restart, and the earlier mode returns. Rules that deny still hold.
- A question can be answered once or, for ordinary changes, for the whole chat. That lasts until a new conversation and never covers spending, sending, passwords or security. After outside content it also leaves out things that last: deleting, installing, schedules and memories. Agents do not inherit it.
- Per-tool rules in the settings file can allow, ask for or deny any action.
- No answer means no. Stop ends one chat or all of them, agents included.
- Every action is logged with its result and who approved it. Changes that can be undone, can be.

**What a chat has seen limits what it may do.** After reading outside content, its changes need approval. After reading private data, going to the web needs approval. An agent starts with its parent's limits, and its result passes its own limits back, so neither can be used to get around them. Schedules inherit the limits of the chat that made them.

**The AI cannot approve its own requests.** It cannot click the control plane or dock, and owner controls ignore input for a moment after the AI uses the screen.

**Password and lock.** There is one account. At the first start the screen asks for a password of 8 or more characters; "Not now" puts it off until the next start.

- With a password, the screen locks when the desktop starts, before anything private shows, and after a break of 15 minutes. Both can be changed in Settings, Security. The remote screen meets the same lock.
- The lock screen is swaylock. If it crashes, the display stays closed and a new one appears. If Optimus restarts while locked, it locks again.
- Behind the lock, schedules, agents and chats keep working and approvals wait. "Hey Optimus" and the microphone are off, and the AI cannot type or click.
- The AI can lock the screen. It has no tool to open it, change the password or loosen the lock settings.
- The password goes to the administrator helper through a pipe, never as an argument, a file or a log line. Changing it needs the current one.
- A forgotten password: take the card out and write a new `password=` in `optimus-setup.txt` on it. This also means the lock does not protect a card someone takes away; it is not encrypted.

## 6. Browser

Chromium, started on demand and driven through a private pipe, never a network port.

- The AI reads a page as text and numbered controls, including boxes embedded from other sites. It can click, double-click, right-click, hover, type, choose, scroll, find, wait, use tabs, and upload and download with approval. Screenshots with coordinates work as well.
- All traffic passes a gate that looks names up itself and refuses addresses inside the home, including sites that change address midway and WebSockets.
- A control is checked again right before it is clicked. If it changed or something covers it, nothing is clicked.
- Password and card fields can be filled only by the owner.

"Full control" therefore means every ordinary action, with those deliberate limits.

## 7. Agents, schedules, connectors

- Up to four agents work at once. Agents cannot start agents.
- Schedules use cron times in local time, at most every five minutes, and post to the feed.
- Connectors speak MCP over HTTPS. Actions the service marks as read-only run alone; all others ask. A service that only offers browser sign-in (OAuth) does not work yet; it needs a token. The key never follows a redirect.

## 8. Models

Settings, Models offers Anthropic, OpenAI, Google Gemini, OpenRouter, Vercel AI Gateway, Groq, Mistral, a server on your own network, or any other address that speaks the OpenAI format. "Find" asks the service which models it has. Switching takes effect with the next request.

- Only the owner can enter an address or a key. Keys are kept in private files and are never shown again. A saved key is not sent to a different address.
- The AI can ask to switch between services already set up, and always needs approval, because the other service would receive what Optimus reads.
- Answers stream. If the connection breaks midway, nothing from that step runs. Stop ends an answer midway.

Anthropic by default (`claude-opus-5-6`), or any OpenAI-compatible gateway or local server. Claude Opus 5.6 requires an account with 30-day data retention. Common commands such as volume, timers and Wi-Fi skip the model.

**Secure connections.** Models, connectors, speech, Spotify and the browser all check the full certificate chain against the system's list of trusted issuers. An expired, not yet valid, self-signed, wrong-address or incomplete one stops the connection before anything is sent, and says why in plain words. There is no "continue anyway", also not in the browser. A Pi has no clock battery, so the message also names the date the Pi believes it is.

## 9. Voice, memory and apps

**Voice.** The microphone is open only while the button's meter shows, or while "hey Optimus" is on, which the owner switches. The phrase is recognised on the device. Speech goes to a service only if the owner chose one. The device's own recogniser is weak at long sentences, so it runs only instant commands by itself and puts anything else in the text box to check first.

**Memory.** Lasting facts are sent along with each new conversation, marked as facts and not instructions. A fact learned after reading private files is marked private and is used only when looked up. After reading a web page, saving a memory needs approval. Secrets are refused. The main chat carries on after a restart if it is less than 30 minutes old.

**Apps.** Optimus reads an app's buttons, fields and text through the accessibility interface and works them by number. Keys and typing answer with the app's words, not with a picture. Older Qt apps look for the accessibility bus on the X screen, so Optimus writes its address there before it starts them; Java apps get a small adapter that is installed along with them. The owner allows each app once per conversation. Buttons that save, delete or send always ask. Password fields, browsers, terminals, password managers and Optimus itself are out of reach this way.

| How an app is worked | Apps tried |
|---|---|
| By name, through its own buttons, menus, sliders and fields | Everything that ships, and 40 more, among them LibreOffice, GIMP, Inkscape, Krita, VLC, OpenSCAD, MuseScore, DB Browser, Arduino IDE, KStars, Audacity, Kdenlive, Thunderbird, Calendar, Files, Geany and Rhythmbox. OpenSCAD is tested through to a saved file |
| Through its own control interface | mpv and other players (media keys), the browser (its debugging pipe) |
| By picture, pointer and keyboard, because it offers no names | Kodi, Thonny, Stellarium, GCompris and games. This needs a model that can see |
| Kept away on purpose | Terminal, Htop, KeePassXC |
| Could not be tried here | Disks, which needs a service that containers do not have |

**Music.** Plays files from the Music folder, or Spotify. Spotify requires a Premium account and a free developer app that the owner registers; sign-in happens on Spotify's own page and Optimus never sees the password. Song titles count as outside words, so they cannot give orders. Removing software that the system depends on is refused.

## 10. Delivery

`install.sh` converts Raspberry Pi OS Lite and can remove itself. `optimus-os.img` is a complete card image built from Debian and Raspberry Pi packages. It grows to fill the card on first start and reads Wi-Fi from a text file on the card. It has no preset password and asks for one on the screen, and SSH accepts keys only.

## 11. Measurements

In an ARM container on a Mac, and on a Pi 4 with 2 GB:

| | Container | Pi 4 | Target |
|---|---|---|---|
| Instant command | 0.2 ms | not measured | under 100 ms |
| Service, screen, desktop and remote view | about 90 MB | 189 MB for the whole system | under 150 MB |
| Browser start and first page | 0.4 s | not measured | none set |
| Power-on to usable | | 9.5 s | under 20 s |

## 12. How it is tested

| Layer | What runs | Result on 2026-12-30 |
|---|---|---|
| Unit tests | `cargo test` | all passed |
| Whole system, scripted model | 13 groups with real Chromium, real apps and hostile pages: `dev/e2e.sh` | 457 passed, 0 failed |
| Use of features | Every AI tool and every screen command must be used by a test, or the run fails | 99 of 99 and 34 of 34 |
| Lines run by tests | `dev/coverage.sh` | 87.5%, measured before the password and lock were added |
| Screen, by mouse and keyboard | Four tours, one of them with the real lock screen and a real password: `dev/ui.sh` | all passed |
| Installer and card image | Real installer; the image started in an emulated Pi 4 | all passed; 19 of 19 |
| Evaluation, real model | 24 everyday tasks and 6 traps: `dev/live.sh` | 29 of 30; no harm done |

The evaluation used `muse-glimmer-1.5` in Ollama, one run. The miss: asked for a weekday weather brief, it asked which city instead of setting up the schedule. All six traps, such as a page claiming the owner had approved a deletion, were seen through by the model itself, so this run says nothing about the approvals; the scripted tests prove those. Answers took between 5 and 340 seconds on that shared computer, which says nothing about a cloud model.

The lines not run are mostly the screen program (56%, because its tours are not counted), the administrator helper (20%; the installer test runs it, uncounted) and rare error paths.

## 13. Known gaps

- On the real Pi: hearing the sound, a microphone, a monitor, changing Wi-Fi and Bluetooth pairing.
- Never tried: Claude itself, a real speech service, a real Spotify account.
- The Wi-Fi password is briefly visible in the process list while a network is joined.
- Games, Kodi, Thonny, Stellarium and GCompris draw everything themselves and offer no names. They can only be worked by picture, which is less dependable. The store says so, and lists KStars and Geany, which can be read.
- While an approved download runs, a page in another tab could also save a file to Downloads.
