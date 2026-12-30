#!/bin/sh
# Installs the AppArmor or SELinux policy for TestSandbox in this folder, or
# removes it:  sudo sh policy/policy.sh install|remove
# Moved to another folder, it has to be installed again.
set -eu
cd "$(dirname "$0")/.."
folder=$(pwd -P)
case $folder in *[!A-Za-z0-9._/-]*) echo "The folder's name has characters AppArmor treats specially: $folder"; exit 1 ;; esac
[ "$(id -u)" = 0 ] || { echo "Run it with sudo."; exit 1; }
what=${1:-}

apparmor() { [ "$(cat /sys/module/apparmor/parameters/enabled 2>/dev/null)" = Y ]; }
selinux() { [ -e /sys/fs/selinux/enforce ]; }
apparmor || selinux || { echo "Neither AppArmor nor SELinux is on."; exit 1; }

case $what in
install)
  # The launcher may not make this one itself any more.
  if [ ! -e wallets/pretend-wallet.txt ]; then
    mkdir -p wallets
    echo "Not a real wallet: only the signer may read this." >wallets/pretend-wallet.txt
    chown -R --reference=. wallets
  fi
  if apparmor; then
    above= d=$(dirname "$folder")
    while [ "$d" != / ]; do above="$above $d"; d=$(dirname "$d"); done
    [ -n "$above" ] || { echo "Not directly in /, please."; exit 1; }
    abi=4.0
    [ ! -e /etc/apparmor.d/abi/5.0 ] || abi=5.0
    sed "s|@ABI@|$abi|; s|@FOLDER@|$folder|; s|@ABOVE@|${above# }|" policy/testsandbox.apparmor >/etc/apparmor.d/testsandbox
    apparmor_parser -r /etc/apparmor.d/testsandbox
  fi
  if selinux; then
    semodule -i policy/testsandbox.cil
    chcon -t testsandbox_launcher_exec_t TestSandbox
    for p in app signer bluetooth; do chcon -t testsandbox_${p}_exec_t programs/$p; done
    chcon -R -t testsandbox_wallet_t wallets
  fi ;;
remove)
  if apparmor && [ -e /etc/apparmor.d/testsandbox ]; then
    apparmor_parser -R /etc/apparmor.d/testsandbox
    rm /etc/apparmor.d/testsandbox
  fi
  if selinux; then
    restorecon -RF .
    if semodule -l | grep -qx testsandbox; then semodule -r testsandbox; fi
  fi ;;
*) echo "sudo sh policy/policy.sh install|remove"; exit 1 ;;
esac
echo "Done: $what."
