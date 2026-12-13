# Beta release checklist

Candidate **v0.1.0-beta.1** uses Arch package **0.1.0-7**. The package
revision increases from earlier local builds so pacman recognizes upgrades.
Reserve a higher revision for the next build, including a stable 0.1.0.

## Local checks

- Run [development checks](../CONTRIBUTING.md) and `cargo audit`. Review
  warnings separately from vulnerability failures. In the first beta lockfile,
  `git2` enters through GPUI test support. Check with
  `cargo tree --locked -e normal,build -i git2` before each release.
- Run `makepkg -s` as a regular user in a clean checkout, then
  `bash scripts/check-package.sh "$(makepkg --packagelist)"`.
  Inspect the generated notices, including generic copyright placeholders.
- Review the diff, tags, commit email addresses and historical private paths
  before changing repository visibility. Run `gitleaks git --redact`.
- Check the security reporting channel, license notices and changelog.
  Confirm the package and source archive match the reviewed revision.
  Record SHA-256 checksums. Keep all artifacts local until approved.

## Physical acceptance

Use a disposable test install with an independent recovery channel such as
SSH. A second eligible keyboard can also be grabbed. Use harmless text
and stop on any stuck input. Record the revision, environment and outcome.

- [ ] Fresh Arch install starts the service without a stuck udev trigger.
      Open the app and confirm only intended keyboards are forwarding.
- [ ] Type on each keyboard. Check modifiers, long presses and intentional
      repeats. Unplug and reconnect a keyboard, then attach another.
- [ ] Press Left Ctrl + Left Alt + Esc. Confirm zero devices forwarding
      with `chatter-daemon control status` and direct typing on all keyboards.
      Resume explicitly and repeat after hotplug.
- [ ] Upgrade a manual configuration. Confirm selectors and settings survive.
- [ ] Check fresh logins with startup forwarding on and off, and with
      Launch at Login disabled. Test tray quit and reopening.
- [ ] Suspend while armed and while released. Confirm that wake restores
      the prior state. Confirm a seat change releases devices.
- [ ] Verify program bypass, special keys, shortcut edits and opt-in sound.
- [ ] Separately opt in a high-rate mouse. Check motion, wheel direction,
      dragging, shortcut holds and emergency release during continuous motion.
- [ ] Remove the package. Verify direct typing, no filtered virtual devices,
      no running service and no remaining chatter ACLs on input or uinput.

Earlier CachyOS builds exercised typing, emergency release, wake and
removal. Repeat these checks on the final candidate. Mock hook tests do
not establish live hardware behavior.
