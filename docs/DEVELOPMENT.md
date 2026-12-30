# Building Optimus OS

## Package and share it

```bash
dev/release.sh
```

It writes everything to give to others into `dist/release/`. GitHub does the same for every release, see [Versions and releases](#versions-and-releases):

| File | For |
|---|---|
| `optimus-os.img.xz` | A fresh card. Raspberry Pi Imager opens it as it is |
| `optimus-os.tgz` | A Pi that already runs Raspberry Pi OS Lite |
| `optimus-os-try.zip` | Trying it without a Pi, with the steps above |
| `install.sh`, `install.ps1`, `compose.yaml` | Installing on Mac, Linux and Windows |
| `SHA256SUMS` | Checking that a download is complete |

Share only the image from this folder. `dist/optimus-os.img` may hold your own SSH key, which would let you into the Pis of others.

`dev/demo/record.sh <folder>` and then `dev/demo/edit.py <folder>` make the demo video. It plays real requests with the model in Ollama on this computer.

## Build and test

Needs Docker on a computer with an ARM processor (Apple Silicon, or ARM Linux). First build the tools: `docker build -t optimus-dev -f dev/Dockerfile dev`.

| Command | What it does |
|---|---|
| `dev/e2e.sh` | Attack and behaviour tests with real Chromium and real apps, in 13 groups. Fails if a feature has no test |
| `dev/by-name.sh` | Works OpenSCAD, VLC and Arduino by the names of their controls through to a saved file, without a picture |
| `dev/every-app.sh <image>` | Opens every app in an image that has some installed and shows how Optimus can work each |
| `dev/coverage.sh` | The same plus unit tests, and which lines they ran |
| `dev/live.sh` | Scores a real model on 30 tasks, including pages and files that try to trick it: one in Ollama on this computer, or `dev/live.sh claude` with your key |
| `dev/ui.sh <folder>` | Drives the real desktop and saves pictures. `EXTRA=1` runs the second tour (voice, quick settings, memory, store), `EXTRA=music` the third, `EXTRA=calendar` the calendar and the ways to allow more, `EXTRA=lock` the one for the password and the lock |
| `dev/run.sh cargo test -p optimus` | Unit tests |
| `dev/package.sh` | Writes `dist/optimus-os.tgz` |
| `dev/image.sh [public key file]` | Writes `dist/optimus-os.img` |
| `dev/boot-test.sh [folder]` | Starts the image in an emulated Pi 4 and checks it |

The design is in [DESIGN.md](DESIGN.md). The interface uses [Slint](https://slint.dev), whose licence matters if you distribute this: GPLv3, royalty-free with attribution, or commercial.

## Versions and releases

Releases publish themselves. After a push to `main` whose tests pass, GitHub works out the next version, builds everything, starts the card image in an emulated Raspberry Pi 4, installs the container the way people will, and only then creates the tag and the release with its files. A push that changes nothing people install, such as documents or tests, publishes nothing.

The commit messages choose the number:

| Message | From 0.1.0 | From 1.0.0 |
|---|---|---|
| `Fix the clock` (anything else) | 0.1.1 | 1.0.1 |
| `feat: play radio stations` | 0.2.0 | 1.1.0 |
| `feat!: new settings file`, or `BREAKING CHANGE` in the text | 0.2.0 | 2.0.0 |

To choose it yourself, such as for 1.0.0, or to build and test without publishing: Actions, Release, "Run workflow". `optimus version` says which version is running. The number is written into the source during the build only, so the files here always say 0.1.0.
