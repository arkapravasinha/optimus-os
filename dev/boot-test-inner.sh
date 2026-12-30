#!/bin/sh
# Runs inside the image container; see boot-test.sh. Emulation is far slower than a Pi, so its times mean nothing.
set -eu; I=/tmp/card.img; cp --sparse=always /src/dist/${IMG:-optimus-os.img} $I
truncate -s 8G $I # A bigger card than the image, as in real life.
export MTOOLS_SKIP_CHECK=1; B=$I@@4M
sed 's/^wifi_name=/wifi_name=Home "Net" 5G/; s/^wifi_password=/wifi_password=pa$$ word;1/; s/^wifi_country=/wifi_country=in/; s|^timezone=|timezone=Asia/Kolkata|; s/^password=/password=testpass123/' /src/system/image/optimus-setup.txt > /tmp/s.txt
mcopy -o -i $B /tmp/s.txt ::optimus-setup.txt; mcopy -i $B ::kernel8.img ::bcm2711-rpi-4-b.dtb ::cmdline.txt /tmp/
cat > /tmp/check <<'IN'
#!/bin/sh
say() { echo "TEST $*" > /dev/kmsg; }
ok() { n=$1; shift; if "$@" >/dev/null 2>&1; then say "PASS $n"; else say "FAIL $n"; fi; }
u() { systemctl --user -M optimus@ "$@"; }
for i in $(seq 90); do u is-active -q optimusd optimus-shell optimus-vnc && break; sleep 2; done; sleep 8
for s in optimusd optimus-shell optimus-vnc; do ok "$s runs by itself" u is-active $s; done
ok "Optimus answers" runuser -u optimus -- env XDG_RUNTIME_DIR=/run/user/1000 optimus timers
runuser -u optimus -- sh -c 'export XDG_RUNTIME_DIR=/run/user/1000; WAYLAND_DISPLAY=$(cd /run/user/1000 && ls -d wayland-? | head -1) grim /tmp/shot.png' 2>&1 | while read l; do say "picture: $l"; done
# An empty screen makes a tiny picture; the real one is about 50 KB.
ok "screen shows Optimus" sh -c '[ $(stat -c %s /tmp/shot.png) -gt 25000 ]'
cp /tmp/shot.png /boot/firmware/shot.png; sync
ok "system fills the card" sh -c '[ $(df -m --output=size / | tail -1) -gt 6500 ]'
ok "the screen locks at the start" sh -c 'pgrep -u optimus -x swaylock && [ "$(cat /run/user/1000/optimus-locked)" = locked ]'
ok "Wi-Fi was set up from the file" sh -c 'nmcli -g 802-11-wireless.ssid connection show setup | grep -qF "Home \"Net\" 5G"'
ok "Wi-Fi password is exact and private" sh -c 'nmcli -s -g 802-11-wireless-security.psk connection show setup | grep -qF "pa\$\$ word" && [ $(stat -c %a /etc/NetworkManager/system-connections/setup.nmconnection) = 600 ]'
ok "passwords are gone from the card file" sh -c '! grep -qE "testpass|word;1" /boot/firmware/optimus-setup.txt'
ok "country and time zone set" sh -c 'grep -q regdom=IN /boot/firmware/cmdline.txt && [ "$(date +%Z)" = IST ]'
ok "SSH takes keys only" sh -c 'sshd -T | grep -qx "passwordauthentication no" && systemctl is-active ssh'
ok "no port open except SSH" sh -c '[ -z "$(ss -Hltn | grep -vE "(127.0.0.[0-9]+|\[::1\]|:22 |:22$)" | grep -v ":22 ")" ]'
ok "compressed memory on" sh -c 'swapon --show | grep -q zram'
ok "root certificates are there" sh -c '[ $(grep -c BEGIN /etc/ssl/certs/ca-certificates.crt) -gt 100 ]'
ok "the clock sets itself" systemctl is-active systemd-timesyncd
ok "a keyboard is always there" pgrep -u optimus -x wtype
ok "is Optimus OS" grep -q '^NAME="Optimus OS"' /etc/os-release
ok "owner has no free administrator rights" sh -c '! runuser -u optimus -- sudo -n id'
systemctl --failed --no-legend --plain | cut -d' ' -f1 | while read f; do say "stopped unit: $f"; done
u --failed --no-legend --plain | cut -d' ' -f1 | while read f; do say "stopped user unit: $f"; done
say "memory: $(free -m | awk '/Mem/{print $3 " of " $2}') MB"; say END; sleep 2; poweroff -f
IN
printf '[Unit]\nAfter=optimus-desktop.service\n[Service]\nExecStart=/bin/sh /check\n[Install]\nWantedBy=multi-user.target\n' > /tmp/check.service
P="$I?offset=$((260*1024*1024))"
printf 'write /tmp/check check\ncd /etc/systemd/system\nwrite /tmp/check.service check.service\ncd multi-user.target.wants\nsymlink check.service /etc/systemd/system/check.service\n' > /tmp/d; debugfs -w -f /tmp/d "$P" >/dev/null 2>&1
timeout 540 qemu-system-aarch64 -M raspi4b -m 2G -smp 4 -kernel /tmp/kernel8.img -dtb /tmp/bcm2711-rpi-4-b.dtb -drive file=$I,if=sd,format=raw \
  -append "earlycon=pl011,mmio32,0xfe201000 console=ttyAMA0,115200 console=ttyAMA1,115200 $(sed 's/quiet loglevel=3//; s/console=tty1//' /tmp/cmdline.txt | tr -d '\n')" -display none -serial stdio -monitor none -no-reboot > /tmp/boot.log 2>&1 || true
[ ! -d /shots ] || mcopy -o -i $B ::shot.png /shots/boot.png || true
grep -o "TEST .*" /tmp/boot.log | tr -d '\r' || true; grep -q "TEST END" /tmp/boot.log || { echo "Did not finish. Last lines:"; tail -40 /tmp/boot.log; exit 1; }
