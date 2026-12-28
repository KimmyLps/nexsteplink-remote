# Prints a server's state for `domain/monitoring.rs`. Reads only, and works with BusyBox.
export LC_ALL=C
[ -r /proc/uptime ] && [ -r /proc/stat ] || exit 0
echo @@uptime; cat /proc/uptime
echo @@system; uname -n; uname -r; uname -m
echo @@os; grep '^PRETTY_NAME=' /etc/os-release 2>/dev/null
echo @@load; cat /proc/loadavg
echo @@cpu; grep '^cpu' /proc/stat
echo @@memory; cat /proc/meminfo
echo @@blocks; ls /sys/block 2>/dev/null
echo @@disks; cat /proc/diskstats 2>/dev/null
echo @@network; cat /proc/net/dev
# Only local disks: asking a network share that is gone would wait forever.
echo @@mounts
set --
while read -r _ path type _; do
  case $type in
    ext[234] | xfs | btrfs | zfs | f2fs | jfs | reiserfs | bcachefs | vfat | exfat | ntfs | ntfs3 | fuseblk) ;;
    overlay) [ "$path" = / ] || continue ;;
    *) continue ;;
  esac
  # The kernel writes a space in a path as \040.
  case $path in *\\*) path=$(printf "$(printf %s "$path" | sed 's/%/%%/g')") ;; esac
  set -- "$@" "$path"
done < /proc/mounts
[ $# -eq 0 ] || df -kP "$@" 2>/dev/null | sed 1d
if command -v who >/dev/null; then echo @@users; who 2>/dev/null; fi
echo @@temperatures
grep -Hs . /sys/class/hwmon/hwmon*/name /sys/class/hwmon/hwmon*/temp*_label /sys/class/hwmon/hwmon*/temp*_input \
  /sys/class/thermal/thermal_zone*/type /sys/class/thermal/thermal_zone*/temp
echo @@page; getconf PAGESIZE 2>/dev/null
echo @@owners; stat -c '%n %U' /proc/[0-9]* 2>/dev/null
# Last, because any user can choose a process's name.
echo @@processes
cat /proc/[0-9]*/stat 2>/dev/null |
  sed -n 's/^\([0-9]*\) (\(.*\)) \(.\)\( [-0-9]*\)\{10\} \([0-9]*\) \([0-9]*\)\( [-0-9]*\)\{6\} \([0-9]*\) [0-9]* \([0-9]*\) .*/\1 \3 \5 \6 \8 \9 \2/p'
