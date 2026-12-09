# The Linux agent

The agent (`glassdeck`) runs on the PC as a systemd **user** service. It needs no root. A deck reaches it on TCP 8788 over mutual TLS, and only after it has paired.

## Install or update

You need Rust stable 1.85 or newer (the code uses edition 2024). Nothing else: TLS is pure Rust and D-Bus is spoken without libdbus, so no `pkg-config` or `-dev` packages are needed.

From the repository root:

```sh
cd agent
cargo build --release -p glassdeckd          # the glassdeckd crate builds the `glassdeck` binary
install -Dm755 target/release/glassdeck ~/.local/bin/glassdeck
install -Dm644 packaging/glassdeck.service ~/.config/systemd/user/glassdeck.service
systemctl --user daemon-reload
systemctl --user enable --now glassdeck      # after an update: systemctl --user restart glassdeck
```

### Updating safely

On a PC that already runs the agent, use `agent/packaging/deploy.sh` instead of the steps above. It builds from the checkout, installs, restarts and checks that the agent comes up healthy; if it doesn't, it puts the previous binary (`glassdeck.prev`) back by itself. `deploy.sh --rollback` goes back by hand, and `deploy.sh --check` only runs the health check. **Close Extra Display first** and save your work: restarting the agent while it's open can crash GNOME ([DISPLAY.md](DISPLAY.md) §9).

### Keeping it running without a login

A user service stops when you log out and doesn't start after a reboot until you log in. To keep the agent up without a login:

```sh
loginctl enable-linger "$USER"
```

The agent then answers decks with no one logged in, but desktop features (media, audio, displays) still need a logged-in graphical session.

It then starts before you log in, and can't see the desktop you log in to later. So also install the unit that restarts it at each login, or Monitors and Extra Display stay unavailable after a reboot:

```sh
install -Dm644 packaging/glassdeck-login.service ~/.config/systemd/user/glassdeck-login.service
systemctl --user daemon-reload
systemctl --user enable glassdeck-login
```

## Use

| Command | Does |
|---|---|
| `glassdeck status` | Shows whether the agent is running, its host id, and how many decks are paired and connected. If the agent is down it prints `Can't reach the GlassDeck agent …` with a hint (`systemctl --user status glassdeck`) and exits 1 |
| `glassdeck pair [--minutes N]` | Opens a pairing window and shows a 6-digit code to type on the deck. When the deck connects, it shows the deck's name and four words. Approve with `y` only if the deck shows the same words. See [Pairing](#pairing) |
| `glassdeck devices` | Lists paired decks and what each may do |
| `glassdeck devices grant <deck> <permission>…` | Allows more, e.g. `power.shutdown` |
| `glassdeck devices ungrant <deck> <permission>…` | Takes permissions away |
| `glassdeck devices revoke <deck>` | Unpairs the deck and disconnects it at once |
| `glassdeck controller pair <ip:port>` / `forget` | Pairs this agent with the registry controller, once (run `glassdeck pair` there first), or forgets it. See [REGISTRY.md](REGISTRY.md) |
| `glassdeck run` | Runs the agent itself. systemd starts this; run it by hand only to debug, with the service stopped |

All commands except `run` talk to the running agent, so it must be up.

### Naming a deck

`<deck>` is the deck's exact name, or the first 6 or more characters of its id (case doesn't matter for the id). If more than one deck matches, for example two decks with the same name, the command changes nothing and fails with `'<deck>' matches more than one device; use more of its id`. Use `glassdeck devices` to see the ids. If nothing matches, it fails with `no device matches '<deck>'`.

### Pairing

- The window lasts 5 minutes by default. `--minutes` sets 1 to 15.
- Three wrong codes close the window.
- If no deck pairs in time, the command says the window timed out and exits non-zero. Run `glassdeck pair` again.
- A paired deck that hasn't connected for 90 days must pair again.

### Permissions

A new deck gets the five permissions marked *default*. Anything that ends processes, shuts the PC down or changes settings must be granted on the PC.

| Permission | Default | Allows |
|---|---|---|
| `monitor.read` | default | System info and live telemetry, the process list |
| `audio` | default | The mixer (volumes, devices) and the soundboard |
| `media` | default | Media player control (play, pause, skip) |
| `apps.launch` | default | Listing and launching installed apps |
| `apps.windows` | | Listing open windows (titles included) and moving them between screens. Needs the GlassDeck windows extension. Grant: `glassdeck devices grant <deck> apps.windows` |
| `power.lock` | default | Locking the session |
| `power.shutdown` | | Suspend, reboot and shut down, and cancelling a scheduled one |
| `process.kill` | | Ending processes. Session, desktop and system processes are always refused |
| `services.control` | | Starting, stopping, restarting, enabling and disabling systemd units (protected units are refused) |
| `display.extend` | | Extra Display: adding a virtual monitor on this PC ([DISPLAY.md](DISPLAY.md)) |
| `display.configure` | | Changing the real monitors' arrangement, and saved layouts (DISPLAY.md §8) |
| `hub.sync`, `registry.admin` | | The hub and the registry, only when they're turned on ([HUB.md](HUB.md), [REGISTRY.md](REGISTRY.md)) |

A permission name is lowercase words joined by dots (`a-z`, `0-9`, `_`), at most 64 characters. `grant` rejects anything else. It doesn't reject well-formed names that no module uses, so check the spelling.

## Files

| Path | Holds |
|---|---|
| `~/.config/glassdeck/config.json` | Agent settings, see below. Written with defaults on first start, then only read |
| `~/.config/glassdeck/host.pem` | The PC's private key (0600). Deleting it makes every deck pair again |
| `~/.config/glassdeck/devices.json` | Paired decks and their permissions |
| `~/.local/state/glassdeck/audit.jsonl` | Every consequential action: who, what and when. Parameters are stored only as a digest |
| `$XDG_RUNTIME_DIR/glassdeck/control.sock` | The socket the commands above use. Only your user can reach it |

`config.json` with its defaults:

```json
{
  "listen": ["[::]:8788"],
  "advertise": true,
  "name": "",
  "modules": {}
}
```

| Key | Means |
|---|---|
| `listen` | Addresses to listen on. `[::]:8788` covers IPv4 and IPv6 |
| `advertise` | Announce the PC on the LAN through Avahi |
| `name` | Name shown to decks. Empty means the hostname |
| `modules` | Per-module settings, by module id |

A key you leave out keeps its default. Restart the agent after editing.

**Naming fans** (`modules.system.fans`). Sys Health lists fans by the board driver's names, which can be wrong: on the i7's MSI PRO H610M-G, `nct6687` calls CPU_FAN "System Fan #3" and SYS_FAN1 "System Fan #5". To name a fan and say what's plugged into it, use its id from the telemetry (`hwmon:<chip>:fan<N>`):

```json
"modules": {
  "system": {
    "fans": {
      "hwmon:nct6687:fan5": { "label": "CPU FAN", "note": "AIO: pump + 2 radiator fans" },
      "hwmon:nct6687:fan7": { "label": "SYS FAN", "note": "Case fan at the back" }
    }
  }
}
```

A named fan with a note is always listed, so a stopped AIO shows as **stopped**. The board's other headers are listed only while they spin. To find which header is which, load the CPU for a minute and watch which fan speeds up: on the i7 that was fan5.

## Logs

```sh
journalctl --user -u glassdeck -f
```

For more detail, run `systemctl --user edit glassdeck`, add the following, then restart:

```ini
[Service]
Environment=GLASSDECK_LOG=debug
```

## Network

- **Firewall:** if a firewall is on, let your LAN reach TCP 8788. With ufw, replacing the subnet with your own: `sudo ufw allow from 192.168.1.0/24 to any port 8788 proto tcp`. With firewalld: `sudo firewall-cmd --permanent --add-port=8788/tcp && sudo firewall-cmd --reload`.
- **Discovery:** the agent announces `_glassdeck._tcp` through Avahi with `id=<host id>` in the TXT record, so decks can list the PC. The deck still checks the pinned key, so a fake announcement gets nowhere. The agent announces again after Avahi renames the host or restarts, and takes another service name (`pc #2`) if its own is taken. It waits for changes to settle and spaces registrations out (5 s, doubling to 5 min), so a flapping link can't cause a stream of them, and it uses one entry group, so two announcements are never up at once. All of this runs in its own task: without avahi-daemon the agent works as usual, logs a warning, and announces once Avahi appears.

## Trying it without the deck app

`gd-client` has an example deck for testing. Run it from `agent/` with the agent running. Its first argument (`~/deck-test` here) is a folder where the test deck keeps its key (`deck.pem`, keep it private) and the paired host.

In one terminal, open a pairing window:

```sh
glassdeck pair
```

In another, pair with the code it shows. Then approve with `y` in the first terminal:

```sh
cargo run -p gd-client --example deck -- ~/deck-test pair 127.0.0.1:8788 <code> "Test deck"
cargo run -p gd-client --example deck -- ~/deck-test call system.info
cargo run -p gd-client --example deck -- ~/deck-test watch system.telemetry 3
glassdeck devices revoke "Test deck"   # when done
```
