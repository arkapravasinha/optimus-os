#!/bin/sh
# Runs the real installer and remover in a throwaway container. Only service control is faked, since containers have no systemd.
set -e; cp -R /src/dist/optimus-os /tmp/o; cd /tmp/o
apt-get update -q >/dev/null 2>&1; apt-get install -y -q sudo polkitd systemd >/dev/null 2>&1
printf '#!/bin/sh\necho "systemctl $*" >> /tmp/calls\n' > /usr/local/sbin/systemctl; chmod +x /usr/local/sbin/systemctl
SUDO_USER=optimus ./install.sh 2>&1 | tail -4; cat /tmp/calls
visudo -c -q && echo "PASS sudo rules valid"
systemd-analyze verify /etc/systemd/system/optimus-desktop.service --man=no 2>&1 | grep -i optimus || echo "PASS service files valid"
systemd-analyze --user verify /etc/systemd/user/optimusd.service /etc/systemd/user/optimus-shell.service /etc/systemd/user/optimus-vnc.service --man=no 2>&1 | grep -iE 'optimus.*(unknown|invalid|fail)' || echo "PASS user services valid"
su optimus -c 'sudo -n /usr/local/libexec/optimus-priv timezone Asia/Kolkata; sudo -n /usr/local/libexec/optimus-priv install ./evil.deb; sudo -n /usr/local/libexec/optimus-priv remove sudo; sudo -n id 2>&1 | head -1' 2>&1
su optimus -c 'sudo -n /usr/local/libexec/optimus-priv install sl >/dev/null 2>&1; test -x /usr/games/sl && echo "PASS real package installed through the helper"; sudo -n /usr/local/libexec/optimus-priv remove sl >/dev/null 2>&1; test -x /usr/games/sl || echo "PASS and removed"'
su optimus -c 'h="sudo -n /usr/local/libexec/optimus-priv password"; printf "\nshort\n" | $h 2>/dev/null || echo "PASS a short password is refused"
printf "\nfirst one 1\n" | $h && echo "PASS first password set"; printf "guess\nsecond one 2\n" | $h 2>/dev/null || echo "PASS not changed without the current one"; printf "first one 1\nsecond one 2\n" | $h && echo "PASS changed with it"'
su optimus -c 'printf "second one 2\0" | /usr/sbin/unix_chkpwd optimus nonull' && echo "PASS the account opens with the new password"; passwd -S root | grep -q "^root [L*]" && echo "PASS the administrator account was not touched"
[ -s /usr/local/share/optimus/lock.jpg ] && echo "PASS lock picture installed"
SUDO_USER=optimus ./install.sh --remove; ls /usr/local/bin /usr/local/libexec /etc/sudoers.d | grep optimus || echo "PASS nothing left behind"
