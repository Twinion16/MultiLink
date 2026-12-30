# Linux server guide

How to put the MultiLink server on a Linux machine, keep it running and remove it again. You need to know how to open a terminal and connect with SSH. Nothing else is assumed.

**Do not rent or start a public server yet.** That needs the approval of both owners (gate G4, see [G4_TEST_PLAN.md](G4_TEST_PLAN.md)). No part of this guide has been used on a real server.

## What is tested and what is not

| | State |
|---|---|
| Install, start, crash, update, rollback, new keys, stop, uninstall | Tested on GitHub's Ubuntu machine with its real systemd. The server ran inside a network namespace with emulated links (**local**) |
| The server runs without root and with one privilege | Tested the same way |
| Forwarding and NAT rules | Tested in network namespaces |
| A real server at a provider, a real reboot, Debian 13 with systemd | **Not tested** |
| Provider firewall, `ufw`, `firewalld`, Docker on the same machine | **Not tested** |
| Backup and restore on a second machine, system updates, weeks of running | **Not tested** |
| Getting the key onto a Windows computer | **Not tested** in this combination |

## What you get

| File on the server | Purpose |
|---|---|
| `/usr/local/bin/multilink-server` | The server program |
| `/etc/multilink/server.toml` | Settings. No secrets |
| `/etc/multilink/network.env` | Name of the internet interface. No secrets |
| `/etc/multilink/server.pub` | Public key of the server. Clients need it. Not secret |
| `/etc/multilink/server.key` | **Secret.** Private key of the server |
| `/etc/multilink/psk.key` | **Secret.** Second key, shared with the clients |
| `/run/multilink/status.json` | Current state, rewritten every second. Exists only while the server runs |

Two systemd services belong together:

- `multilink-network` turns on forwarding and adds the NAT rules. It runs `scripts/linux/server-network.sh`.
- `multilink-server` is the server. It starts the other service first and never runs without it, because those rules also keep clients away from the machine itself.

`multilink-server` runs as the user `multilink`, not as root. Its only privilege is `CAP_NET_ADMIN`, which it needs to create the tunnel interface. It can write only to `/run/multilink`.

## 1. Before you start

- [ ] A Linux server with systemd 250 or newer, nftables, and a public IPv4 address. This guide assumes **Debian 13**. At least 1 GB of memory.
- [ ] Nothing else runs on it. The firewall chapter explains why.
- [ ] You can log in with an **SSH key**, and password login is off.
- [ ] You know your own public IP address, if it does not change often.

In the commands, replace `SERVER` with the address of the server and `debian` with your login name. Lines for the server start after you have logged in:

```sh
ssh debian@SERVER
```

Install what is needed and check the clock. The login is refused if the clocks of client and server differ by more than two minutes.

```sh
sudo apt update
sudo apt full-upgrade
sudo apt install git nftables unattended-upgrades
timedatectl
```

`timedatectl` must show `System clock synchronized: yes`.

## 2. Open the ports

Do this in the **firewall of your provider**, on its website:

| Direction | Protocol and port | From |
|---|---|---|
| Incoming | UDP 51820 | Anywhere. Phones change their addresses |
| Incoming | TCP 22 (SSH) | Only your own address, if possible |
| Incoming | Everything else | Blocked |
| Outgoing | Everything | Allowed |

Neither the server nor its scripts change this firewall. If your provider has none, stop and ask before you continue.

**Do not turn on `ufw` or `firewalld` as well.** A packet has to pass every firewall on the machine. Both usually block forwarded packets, so clients would connect but have no internet. Docker does the same. If you must use `ufw`, it needs these two rules (not tested, `eth0` is explained in step 5):

```sh
sudo ufw allow 51820/udp
sudo ufw route allow in on multilink0 out on eth0
```

## 3. Build the program

Build on a computer with the **same Linux version** as the server, for example Debian 13 in WSL. A program from a newer system does not start on an older one. Rust 1.100.0 is needed. In a copy of this repository, on the commit that both owners reviewed:

```sh
git status
git rev-parse HEAD
cargo build --release --locked -p multilink-server
sha256sum target/release/multilink-server
```

`git status` must say `nothing to commit`. Write down the commit and the checksum. Then copy the program:

```sh
scp target/release/multilink-server debian@SERVER:
```

## 4. Install

On the server. Replace `COMMIT` with the commit from step 3.

```sh
sha256sum multilink-server
git clone https://github.com/Twinion16/MultiLink.git
cd MultiLink
git checkout COMMIT
sudo sh deploy/linux/install.sh install ~/multilink-server
```

The checksum must be the same as before. The script says what it does and waits for `yes`. It creates the user, the settings and two **new keys**, and prints the public key of the server. It does not start anything. Running it again never replaces settings or keys.

## 5. Settings

**The internet interface.** Show its name:

```sh
ip route show default
```

The name is the word after `dev`, for example `eth0` or `ens3`. Put it behind `WAN=`:

```sh
sudo nano /etc/multilink/network.env
```

**The client.** Every computer needs its own key and its own address. On the Windows computer, `multilinkd new-key client.key.dpapi` creates a private key and prints the public one. Put the **public** key into the last section:

```sh
sudo nano /etc/multilink/server.toml
```

```toml
[[client]]
name = "laptop"
public_key = "the public key that multilinkd printed"
address = "10.77.0.2"
```

For a second computer, add another `[[client]]` section with another name, key and address. If the server has more than one public address, write the one that clients use into `listen`.

Check the result:

```sh
sudo multilink-server check /etc/multilink/server.toml
```

It says `configuration is valid` or names the line that is wrong.

**The shared key.** The client needs the content of `psk.key`. Never send it by chat or e-mail, and never put it into the repository. This command, in PowerShell on the Windows computer, reads it through SSH and stores it encrypted without showing it:

```powershell
ssh debian@SERVER sudo cat /etc/multilink/psk.key | .\multilinkd.exe import-psk psk.dpapi
```

The client also needs the public key of the server (`cat /etc/multilink/server.pub`), its address and port 51820. See `crates/multilink-client/client.example.toml`. Connecting a Windows computer needs gate G3 as well.

## 6. Start

```sh
sudo systemctl start multilink-server
systemctl status multilink-network multilink-server
```

Both must be `active`. When a client has connected successfully, let the server start after every reboot:

```sh
sudo systemctl enable multilink-server
```

## 7. Look at it

**Current state:**

```sh
sudo cat /run/multilink/status.json
```

It shows the connected clients and, for every path, whether it is healthy, its delay (`rtt_us`, in millionths of a second), its loss (`loss_ppm`, per million packets) and the estimated speed. There is no web page and no Prometheus. Nothing listens except UDP 51820.

**Log:**

```sh
journalctl -u multilink-server -o cat -n 50
journalctl -u multilink-server -o cat -f
```

The first shows the last 50 lines, the second follows the log until you press Ctrl+C. If you see nothing, put `sudo` in front. Each line is one JSON object. The log contains client names and **IP addresses**, but no keys and no content of the traffic. Remove the addresses before you show it to anybody.

Limit the space for logs, and with it how long addresses are kept:

```sh
sudo mkdir -p /etc/systemd/journald.conf.d
printf '[Journal]\nSystemMaxUse=200M\nMaxRetentionSec=14day\n' | sudo tee /etc/systemd/journald.conf.d/multilink.conf
sudo systemctl restart systemd-journald
```

## 8. Update and rollback

Build the new version as in step 3 and copy it to the server. Then, in the `MultiLink` folder:

```sh
git fetch
git checkout COMMIT
sudo sh deploy/linux/install.sh install ~/multilink-server
```

The new program must accept your settings, otherwise nothing is replaced. The connection pauses for some seconds and comes back on its own.

If the new version causes trouble:

```sh
sudo sh deploy/linux/install.sh rollback
```

This brings back the program from before the last update. Settings and keys stay as they are. The units and the network script are not rolled back. For that, check out the old commit and install the old program again.

If a **client** also has to be updated, the notes of that version say so.

System updates: `unattended-upgrades` installs security updates. Reboot once a month, or when `/run/reboot-required` exists.

## 9. Backup

You only need two files, and neither is secret:

```sh
ssh debian@SERVER sudo cat /etc/multilink/network.env > network.env
ssh debian@SERVER sudo cat /etc/multilink/server.toml > server.toml
```

**Do not back up the two secret files.** If the server is lost, install a new one, copy the two files back and give the new public key and the new shared key to every client. That takes some minutes and no secret lies around on another computer.

**If a key could have been seen by somebody else**, or a computer with the shared key is lost, make new keys at once. The second command deletes the old ones **for good**:

```sh
sudo systemctl stop multilink-server
sudo rm /etc/multilink/server.key /etc/multilink/server.pub /etc/multilink/psk.key
sudo sh deploy/linux/install.sh install /usr/local/bin/multilink-server
sudo systemctl start multilink-server
```

To lock out one lost computer only, remove its `[[client]]` section and restart the server. A client needs both its own key and the shared key, so it cannot connect anymore.

## 10. The network rules on their own

The service does this for you. To see the rules without changing anything:

```sh
sh scripts/linux/server-network.sh show --wan eth0
sudo nft list table inet multilink
```

The script uses one nftables table of its own, `inet multilink`, and never touches the rules of other programs. Forwarding is one setting for the whole machine. Stopping `multilink-network` deletes the table and puts back the old forwarding setting. The server then stops as well.

## 11. Stop and remove

```sh
sudo systemctl disable --now multilink-server multilink-network
```

Nothing listens anymore, and the rules are gone. To remove the program too:

```sh
sudo sh deploy/linux/install.sh uninstall
```

This keeps the settings and keys. Delete them **for good**, together with the user:

```sh
sudo rm -r /etc/multilink
sudo userdel multilink
```

A stopped server at a provider usually **still costs money**. Delete it on the website of the provider, together with its address, its disks and its snapshots.

## 12. If something does not work

| What you see | What to do |
|---|---|
| `multilink-server` does not start, "dependency failed" | `journalctl -u multilink-network -n 20`. Usually `WAN=` is empty or has the wrong name |
| It starts again and again | `journalctl -u multilink-server -n 20`. Usually `server.toml` has a mistake or still contains the placeholder key |
| `run chmod 600` or a key file cannot be read | Run the install command from step 4 again. It repairs owner and rights |
| `GLIBC` not found | The program was built on a newer Linux. See step 3 |
| The client does not connect | Check the firewall of the provider for UDP 51820, the clock of both computers, and both public keys |
| The client connects but has no internet | Another firewall on the server blocks forwarding. See step 2 |
| `status.json` does not exist | The server is not running |
| Slow | Look at each path in `status.json`. The server cannot be faster than its own connection |
