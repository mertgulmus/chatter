Name: chatter-daemon
Version: %{chatter_version}
Release: %{chatter_release}
Summary: Keyboard and mouse chatter filtering service and desktop controls
License: MIT
URL: https://github.com/mertgulmus/chatter
ExclusiveArch: x86_64
Requires: systemd, systemd-udev, kmod, fontconfig, vulkan-loader, libwayland-client
Requires(post): systemd, systemd-udev, kmod
Requires(preun): systemd
Suggests: pipewire-utils

%description
Linux evdev/uinput filter and desktop controls for bouncing switches.

%install
cp -a %{payload}/. %{buildroot}/

%post
%include %{hooks}
if [ "$1" -eq 1 ]; then
    post_install
else
    post_upgrade
fi

%preun
%include %{hooks}
if [ "$1" -eq 0 ]; then
    pre_remove
fi

%files
%dir /etc/chatter
%config(noreplace) /etc/chatter/devices.toml
%config(noreplace) /etc/xdg/autostart/chatter-autostart.desktop
/usr/bin/chatter-*
/usr/lib/modules-load.d/chatter.conf
/usr/lib/systemd/system/chatter.service
/usr/lib/sysusers.d/chatter.conf
/usr/lib/udev/rules.d/90-chatter.rules
/usr/share/applications/org.chatterblocker.Chatter.desktop
/usr/share/doc/chatter-daemon
%license /usr/share/licenses/chatter-daemon
