# Security and privacy

Chatter can read selected physical input devices and create virtual ones.
The root device helper applies permissions. The system service runs as
`chatter`, and the desktop agent runs as the signed-in user. See the
[design](DESIGN.md) and [input privacy notes](docs/guide.md#input-privacy).

## Report a security issue privately

Use **Security → Report a vulnerability** on the
[Chatter repository](https://github.com/mertgulmus/chatter/security/advisories/new)
when available. If private reporting is unavailable, open a public issue
asking for a private contact channel without including technical details.
Do not post sensitive reports in issues or pull requests.

Include the affected revision, distribution, desktop, expected behavior and
a minimal reproduction using synthetic inputs. Remove key histories, device
serials, usernames, application lists and private paths. Do not send raw
input recordings. Security fixes during beta target the latest revision.

If input behaves unexpectedly, press **Left Ctrl + Left Alt + Esc** on one
selected keyboard. From another session, stop the service with
`sudo systemctl stop chatter.service`. Quit the desktop app and disable
the service before the next login if you need to keep it stopped.
