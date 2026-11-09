#!/bin/sh
# stub: pfSense "pfSsh.php playback gatewaystatus" (VPN gateway down)
[ "$1 $2" = "playback gatewaystatus" ] || exit 1
printf 'Name     Monitor    Source     Delay    StdDev   Loss     Status   Substatus\nWAN_DHCP 8.8.8.8    10.0.0.2   1.234ms  0.3ms    0.0%%     online   none\nVPN_GW   10.8.0.1   10.8.0.2   0ms      0ms      100.0%%   down     highloss\n'
