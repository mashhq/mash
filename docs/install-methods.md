# Other ways to install Ragabond

Choose a [package manager](#install-with-a-package-manager) or
[build from source](#build-from-source). For the installer that starts the
dashboard for you, see the [quick start](../README.md#quick-start).
If you're replacing a version you already use, follow the
[upgrade steps](upgrades.md#upgrade-an-existing-installation).

## Install with a package manager

The packages below use Ragabond's prebuilt releases. They include the browser
dashboard, terminal search, and the tools a connected agent can use. After
installing a package, run `mash init`: it
[starts the Ragabond service and finishes setup](installation.md#start-the-ragabond-service).
Before installing, you can [check the published release downloads](downloads.md)
and [see which installers passed for each release](https://github.com/ragabondhq/ragabond/actions/workflows/release-check.yml).

### Homebrew, macOS or Linux

On Apple silicon macOS or Linux x86-64 or ARM64, install from
[MashHQ's Homebrew formula](https://github.com/mashhq/homebrew-tap/blob/main/Formula/mash.rb).
The full name tells Homebrew which repository to use and selects the
individual formula for [Homebrew's tap trust](https://docs.brew.sh/Tap-Trust).

```sh
brew install mashhq/tap/mash
```

### apt, Debian or Ubuntu

Use this on Debian 12+ or Ubuntu 22.04+ on x86-64 or ARM64.
The MashHQ apt repository publishes signed package metadata. The
`signed-by` setting uses [MashHQ's signing key](https://ragabond.ai/apt/mash-archive-keyring.gpg)
for this repository. You can [inspect the signed metadata](https://ragabond.ai/apt/dists/stable/InRelease)
before adding it.

```sh
curl -fsSL https://ragabond.ai/apt/mash-archive-keyring.gpg | sudo tee /usr/share/keyrings/mash-archive-keyring.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/mash-archive-keyring.gpg] https://ragabond.ai/apt stable main" | sudo tee /etc/apt/sources.list.d/mash.list
sudo apt update && sudo apt install mash-cli
```

The package is `mash-cli` because Debian and Ubuntu already have an unrelated
package named `mash`; the command it installs is still `mash`. The two cannot
be installed together, and apt offers to remove the other one.

The [Ragabond service](installation.md#start-the-ragabond-service) runs without
containers on Linux, so the package does not install Docker. It suggests
Docker with Compose for a service you choose to run in containers, which apt
leaves for you to install.

If you do run the service in Docker, add yourself to its group to use it
without `sudo`, with `sudo usermod -aG docker $USER`, and sign in again.

The same repository has the [desktop app](downloads.md#desktop-app) as
`mash-desktop`. It uses the `mash` that `mash-cli` installs, at the same
version, so `apt upgrade` updates the app and the command together:

```sh
sudo apt install mash-desktop
```

### Scoop, Windows

On Windows x64 or ARM64 with Scoop installed, open PowerShell, add MashHQ's bucket
and install its [Ragabond package](https://github.com/ragabondhq/ragabond/blob/main/bucket/mash.json).
The manifest lists the Windows archive and its SHA-256 hash.

```powershell
scoop bucket add mashhq https://github.com/ragabondhq/ragabond
scoop install ragabondhq/ragabond
```

### mise

With mise installed, use its GitHub backend to install from the
[MashHQ release archives](https://github.com/ragabondhq/ragabond/releases).

```sh
mise use -g github:ragabondhq/ragabond
```

To try a revision that isn't released yet, see
[build from source](#build-from-source).

## Build from source

Use these instructions to try an unreleased revision. Building works on the
same systems as the releases, since Ragabond's search models need a prebuilt ONNX
Runtime for the platform. Build the dashboard first if you want to search
in a browser. Terminal search and agent tools need only the Rust build and
its connector packages.

### Include the web dashboard

To include the dashboard, build its web files before compiling Ragabond. With
Git, [Node.js 24+](https://nodejs.org/en/download), and Rust installed with
[rustup](https://rustup.rs), run these commands in a terminal. The checkout
names the Rust compiler that Ragabond's releases are built with, and rustup
downloads it the first time.

```sh
git clone https://github.com/ragabondhq/ragabond.git
cd mash
npx --yes pnpm@11.28.5 --dir dashboard install --frozen-lockfile
npx --yes pnpm@11.28.5 --dir dashboard run build
```

Continue with the Cargo commands below. When adding the dashboard to an
existing installation, check out the revision you installed before building.

### CLI and agent tools

From the checkout, build the CLI, service and reader executable, then stage
the reader package. Use Git Bash on Windows for the staging command.

```sh
cargo build --release --locked --bin mash --bin mash-server --bin mash-agent-connector
bash tools/stage-connector-readers.sh target/release
```

Add the checkout’s `target/release` directory to your PATH, then run `mash init`, which
[starts the Ragabond service](installation.md#start-the-ragabond-service), and follow
the terminal setup steps.
