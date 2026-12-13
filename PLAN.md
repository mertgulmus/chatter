# Chatter roadmap

## First public beta

The initial target is x86_64 Arch Linux and CachyOS with systemd, logind
and KDE Plasma 6 on Wayland. The main use case is filtering an unreliable
keyboard. Mouse filtering is experimental and requires administrator opt-in.

The filter, device relay, desktop controls, keyboard discovery and Arch
package are implemented. The [release checklist](docs/release.md) tracks
validation separately from feature development.

## Before a stable release

- Collect reports for built-in keyboards, USB keyboards, wireless receivers
  and keyboards with multiple input interfaces.
- Check recovery from disconnects, suspend, session changes and service
  failure across more than one machine.
- Measure high-rate mouse forwarding and wheel behavior with filtering on
  and off. Keep mouse selection opt-in.
- Test the installation and removal paths on stock Arch as well as CachyOS.

## Longer term

Evaluate AUR packaging and additional desktop integrations based on tester
feedback. Keep the system service independent of the desktop toolkit and
keep access to input devices separate from the graphical application.
