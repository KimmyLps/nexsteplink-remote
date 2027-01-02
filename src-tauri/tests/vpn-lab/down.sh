#!/bin/bash
# Takes down what `up.sh` built.
for office in wg ovpn ipsec ssl; do
  if ip netns pids "$office" >/dev/null 2>&1; then
    ip netns pids "$office" | xargs -r kill
    sleep 1
    ip netns del "$office"
    ip link del "v$office" 2>/dev/null || true
  fi
done
exit 0
