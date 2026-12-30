#!/bin/sh
# Runs inside the image container; see image.sh.
set -eu
R=/work/root; mkdir -p /work /etc/apt/keyrings; cp /src/system/image/raspberrypi-archive-keyring.pgp /usr/share/keyrings/
cat > /work/customize <<'IN'
#!/bin/sh
set -eu; R=$1
cp -R /src/dist/optimus-os "$R/tmp/o"
chroot "$R" useradd -m -s /bin/bash -G sudo optimus
chroot "$R" env OPTIMUS_IMAGE=1 SUDO_USER=optimus sh /tmp/o/install.sh; rm -rf "$R/tmp/o"
I=/src/system/image
install -m 755 $I/optimus-setup "$R/usr/local/libexec/"; install -m 644 $I/optimus-setup.service "$R/etc/systemd/system/"; install -m 644 $I/optimus-setup.txt "$R/usr/local/share/optimus/"
if [ -n "$KEY" ]; then
  install -d -m 700 "$R/home/optimus/.ssh"; echo "$KEY" > "$R/home/optimus/.ssh/authorized_keys"; chmod 600 "$R/home/optimus/.ssh/authorized_keys"; chroot "$R" chown -R optimus:optimus /home/optimus/.ssh
fi
printf 'PasswordAuthentication no\nPermitRootLogin no\n' > "$R/etc/ssh/sshd_config.d/optimus.conf"
printf '[zram0]\nzram-size = ram / 2\ncompression-algorithm = zstd\n' > "$R/etc/systemd/zram-generator.conf"
mkdir -p "$R/etc/systemd/journald.conf.d"; printf '[Journal]\nSystemMaxUse=50M\n' > "$R/etc/systemd/journald.conf.d/optimus.conf" 
rm -f "$R/etc/os-release"
printf 'PRETTY_NAME="Optimus OS"\nNAME="Optimus OS"\nID=optimus\nID_LIKE=debian\nVERSION_ID=13\nVERSION_CODENAME=trixie\n' > "$R/etc/os-release"
echo 'Optimus OS \l' > "$R/etc/issue"; : > "$R/etc/motd"
echo optimus > "$R/etc/hostname"; printf '127.0.0.1 localhost\n127.0.1.1 optimus\n::1 localhost\n' > "$R/etc/hosts"
chroot "$R" systemctl enable -q optimus-setup.service NetworkManager.service ssh.service systemd-timesyncd.service bluetooth.service
chroot "$R" systemctl disable -q NetworkManager-wait-online.service 2>/dev/null || true
chroot "$R" systemctl mask -q getty@tty1.service apt-daily.timer apt-daily-upgrade.timer
rm -f "$R"/etc/ssh/ssh_host_*; : > "$R/etc/machine-id"
IN
chmod +x /work/customize
export KEY
mmdebstrap --quiet --variant=minbase --arch=arm64 --components="main contrib non-free non-free-firmware" --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/doc/*' --dpkgopt='path-include=/usr/share/doc/*/copyright' \
  --setup-hook='mkdir -p "$1/usr/share/keyrings" "$1/boot/firmware"; cp /usr/share/keyrings/raspberrypi-archive-keyring.pgp "$1/usr/share/keyrings/"' \
  --include=systemd-sysv,systemd-timesyncd,systemd-zram-generator,dbus,udev,kmod,sudo,passwd,ca-certificates,openssh-server,network-manager,wpasupplicant,iw,wireless-regdb,iproute2,rfkill,bluez,cloud-guest-utils,e2fsprogs,fdisk,dosfstools,tzdata,initramfs-tools,raspi-firmware,linux-image-rpi-v8,firmware-brcm80211 \
  --customize-hook='/work/customize "$1"' trixie "$R" \
  "deb http://deb.debian.org/debian trixie main contrib non-free non-free-firmware" "deb http://deb.debian.org/debian trixie-updates main contrib non-free non-free-firmware" "deb http://deb.debian.org/debian-security trixie-security main contrib non-free non-free-firmware" \
  "deb [signed-by=/usr/share/keyrings/raspberrypi-archive-keyring.pgp] http://archive.raspberrypi.com/debian trixie main"

ID=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
B=$R/boot/firmware; ls $B; ls $B/kernel8.img $B/bcm2711-rpi-4-b.dtb $B/start4.elf >/dev/null
# The kernel can read the card by itself, so the extra start-up stage is skipped.
AUTO=1; if grep -qx CONFIG_EXT4_FS=y $R/boot/config-*v8 && grep -qx CONFIG_MMC_SDHCI_IPROC=y $R/boot/config-*v8; then AUTO=0; fi; echo "extra start-up stage: $AUTO"
echo "console=tty1 root=PARTUUID=$ID-02 rootfstype=ext4 fsck.repair=yes rootwait quiet loglevel=3 logo.nologo vt.global_cursor_default=0" > $B/cmdline.txt
printf 'arm_64bit=1\narm_boost=1\ndisable_splash=1\nboot_delay=0\nauto_initramfs=%s\ndtparam=audio=on\ndtoverlay=vc4-kms-v3d\nmax_framebuffers=2\ndisable_fw_kms_setup=1\ndisable_overscan=1\ncamera_auto_detect=0\n' $AUTO > $B/config.txt
cp /src/system/image/optimus-setup.txt $B/
printf 'PARTUUID=%s-01 /boot/firmware vfat defaults,umask=0077 0 2\nPARTUUID=%s-02 / ext4 defaults,noatime 0 1\n' $ID $ID > $R/etc/fstab

mv $B /work/boot; mkdir $B
MB=$(( $(du -sm $R | cut -f1) * 115 / 100 + 300 )); truncate -s 256M /work/boot.fs; truncate -s ${MB}M /work/root.fs
mkfs.vfat -F 32 -n OPTIMUS /work/boot.fs >/dev/null; mcopy -s -i /work/boot.fs /work/boot/* ::
mke2fs -q -t ext4 -L optimus -d $R /work/root.fs
O=/src/dist/${IMG:-optimus-os.img}; rm -f $O; truncate -s $((MB + 264))M $O
printf 'label: dos\nlabel-id: 0x%s\nstart=8192, size=524288, type=c\nstart=532480, type=83\n' $ID | sfdisk -q $O
dd if=/work/boot.fs of=$O bs=1M seek=4 conv=notrunc,sparse status=none; dd if=/work/root.fs of=$O bs=1M seek=260 conv=notrunc,sparse status=none
sfdisk -l $O; du -sm $R | cut -f1; ls -lh $O
