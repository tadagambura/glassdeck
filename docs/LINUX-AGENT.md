# The Linux agent

The agent (`glassdeck`) runs on the PC as a systemd **user** service. It needs no root. A deck reaches it on TCP 8788 over mutual TLS, and only after it has paired.

## Install or update

```sh
cd agent
cargo build --release -p glassdeckd
install -Dm755 target/release/glassdeck ~/.local/bin/glassdeck
install -Dm644 packaging/glassdeck.service ~/.config/systemd/user/glassdeck.service
systemctl --user daemon-reload
systemctl --user enable --now glassdeck      # after an update: systemctl --user restart glassdeck
```

## Use

| Command | Does |
|---|---|
| `glassdeck status` | Shows whether the agent is running, its host id, and how many decks are paired and connected |
| `glassdeck pair` | Shows a 6-digit code to type on the deck. When the deck connects, it shows the deck's name and four words. Approve with `y` only if the deck shows the same words |
| `glassdeck devices` | Lists paired decks and what each may do |
| `glassdeck devices grant <deck> <permission>…` | Allows more, e.g. `power.shutdown` |
| `glassdeck devices ungrant <deck> <permission>…` | Takes permissions away |
| `glassdeck devices revoke <deck>` | Unpairs the deck and disconnects it at once |

`<deck>` is the deck's name, or the first 6 or more characters of its id.

A new deck gets `monitor.read audio media apps.launch power.lock`. Anything that ends processes, shuts the PC down or changes settings must be granted on the PC.

## Files

| Path | Holds |
|---|---|
| `~/.config/glassdeck/config.json` | Listen addresses, LAN announcement on or off, display name, per-module settings |
| `~/.config/glassdeck/host.pem` | The PC's private key (0600). Deleting it makes every deck pair again |
| `~/.config/glassdeck/devices.json` | Paired decks and their permissions |
| `~/.local/state/glassdeck/audit.jsonl` | Every consequential action: who, what and when. Parameters are stored only as a digest |
| `$XDG_RUNTIME_DIR/glassdeck/control.sock` | The socket the commands above use. Only your user can reach it |

Logs: `journalctl --user -u glassdeck -f`. Set `GLASSDECK_LOG=debug` in the unit's environment for more detail.

## Network

- **Firewall:** if ufw is enabled, allow the LAN in: `sudo ufw allow from 192.168.1.0/24 to any port 8788 proto tcp`.
- **Discovery:** the agent announces `_glassdeck._tcp` through Avahi with `id=<host id>` in the TXT record, so decks can list the PC. The deck still checks the pinned key, so a fake announcement gets nowhere.

## Trying it without the deck app

```sh
cargo run -p gd-client --example deck -- ~/deck-test pair 127.0.0.1:8788 <code> "Test deck"
cargo run -p gd-client --example deck -- ~/deck-test call system.info
cargo run -p gd-client --example deck -- ~/deck-test watch system.telemetry 3
glassdeck devices revoke "Test deck"   # when done
```
