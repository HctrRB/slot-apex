#!/bin/sh
# Bluetooth Audio & Controllers for slot.apex, through BaseOS BlueZ + BlueALSA.
# Adapted from unslot's hardware-verified RG XX BaseOS Bluetooth helper.
#
#   slotbt.sh up              attach chip, start bluetoothd & bluealsa, power on
#   slotbt.sh down            power off, save pairings to card, stop daemons
#   slotbt.sh scan SECS       scan for nearby devices for SECS seconds
#   slotbt.sh devices         list known devices: DEV mac|paired|connected|icon|name
#   slotbt.sh pair MAC        pair, trust, connect; save pairings
#   slotbt.sh connect MAC | disconnect MAC | forget MAC
set -u
[ -z "${AGS_RADIO_TRACE:-}" ] || { exec 2>> "$AGS_RADIO_TRACE"; set -x; }

BTCTL="${AGS_BLUETOOTHCTL:-bluetoothctl}"
SYSTEMCTL="${AGS_SYSTEMCTL:-systemctl}"
SETBT="${AGS_SETBT:-/mnt/vendor/ctrl/setBluetooth.sh}"
BLUEALSA="${AGS_BLUEALSA:-bluealsa}"
RFKILL="${AGS_RFKILL:-rfkill}"
HCIATTACH="${AGS_HCIATTACH:-rtk_hciattach}"
HCI="${AGS_HCI:-/sys/class/bluetooth/hci0}"
TIMEOUT="${AGS_TIMEOUT:-timeout}"
HCI_WAIT_S="${AGS_HCI_WAIT_S:-7}"
INPUT="${AGS_INPUT:-/sys/class/input}"
STORE="${AGS_BTSTORE:-/var/lib/bluetooth}"
SAVED="${AGS_BTSAVED:-$(cd "$(dirname "$0")/.." && pwd)/Config/bluetooth}"

ctl() {
	t="$1"
	shift
	$TIMEOUT "$t" $BTCTL "$@"
}

has_devices() {
	ls "$1"/*/*/info >/dev/null 2>&1
}

restore() {
	[ -d "$SAVED" ] || [ ! -d "$SAVED.new" ] || mv "$SAVED.new" "$SAVED"
	has_devices "$SAVED" || return 0
	has_devices "$STORE" && return 0
	mkdir -p "$STORE"
	cp -a "$SAVED"/. "$STORE"/ 2>/dev/null || return 0
	$SYSTEMCTL stop bluetooth >/dev/null 2>&1 || true
}

save() {
	[ -d "$STORE" ] || return 0
	[ "${1:-}" = forgot ] || has_devices "$STORE" || ! has_devices "$SAVED" || return 0
	rm -rf "$SAVED.new"
	mkdir -p "$(dirname "$SAVED")"
	cp -a "$STORE" "$SAVED.new" 2>/dev/null || { rm -rf "$SAVED.new"; return 0; }
	rm -rf "$SAVED"
	mv "$SAVED.new" "$SAVED"
	sync
}

bt_up() {
	restore
	$RFKILL unblock bluetooth 2>/dev/null || true
	if [ ! -d "$HCI" ] && [ -f "$SETBT" ]; then
		/bin/rm -f /tmp/.init_bt
		/bin/sh "$SETBT" init >/dev/null 2>&1 || true
		w=0
		while [ ! -d "$HCI" ] && [ "$w" -lt $((HCI_WAIT_S * 4)) ]; do
			sleep 0.25 2>/dev/null || sleep 1
			w=$((w + 1))
		done
	fi
	[ -f "$SETBT" ] && /bin/sh "$SETBT" enable >/dev/null 2>&1
	$SYSTEMCTL start bluetooth >/dev/null 2>&1 || true
	ctl 3 power off >/dev/null 2>&1 || true
	n=0
	until ctl 3 power on 2>/dev/null | grep -q succeeded; do
		n=$((n + 1))
		[ "$n" -ge 5 ] && return 1
		sleep 1
	done
	ctl 3 pairable on >/dev/null 2>&1 || true
	if ! pidof "$(basename "$BLUEALSA")" >/dev/null 2>&1; then
		$BLUEALSA -p a2dp-source >/dev/null 2>&1 &
	fi
	return 0
}

bt_down() {
	ctl 3 power off >/dev/null 2>&1 || true
	killall "$(basename "$BLUEALSA")" 2>/dev/null || true
	$SYSTEMCTL stop bluetooth >/dev/null 2>&1 || true
	save
	$RFKILL block bluetooth 2>/dev/null || true
	killall "$(basename "$HCIATTACH")" 2>/dev/null || true
	return 0
}

report() {
	inputs=" $(cat "$INPUT"/input*/uniq 2>/dev/null | tr 'a-f\n' 'A-F ') "
	ctl 5 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g' | awk -v inputs="$inputs" '
function flush() {
	if (mac == "") return
	if (name == "") name = alias
	up = conn == "yes" && paired == "yes"
	if (up && (icon == "input-gaming" || icon == "input-joystick") && index(inputs, " " mac " ") == 0) up = 0
	printf "DEV %s|%s|%s|%s|%s\n", mac, paired, up ? "yes" : "no", icon, name
	mac = ""
}
$1 == "Device" && $3 ~ /^\(/ { flush(); mac = toupper($2); name = alias = paired = conn = icon = ""; next }
{ line = $0; sub(/^[ \t]+/, "", line) }
line ~ /^Name: / { name = substr(line, 7) }
line ~ /^Alias: / { alias = substr(line, 8) }
line ~ /^Paired: / { paired = substr(line, 9) }
line ~ /^Connected: / { conn = substr(line, 12) }
line ~ /^Icon: / { icon = substr(line, 7) }
END { flush() }'
}

bt_devices() {
	ctl 5 devices 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g' | sed -n 's/^Device \([0-9A-Fa-f:]\{17\}\) .*/info \1/p' |
		report
}

connected() {
	echo "info $1" | report | grep -q '^DEV [^|]*|yes|yes|'
}

came_up() {
	n=0
	until connected "$1"; do
		n=$((n + 1))
		[ "$n" -ge 10 ] && return 1
		sleep 0.5
	done
}

bt_pair() {
	out="$(mktemp)"
	{
		n=0
		until grep -q 'Agent registered' "$out" || [ "$n" -ge 10 ]; do
			sleep 0.5
			n=$((n + 1))
		done
		echo "pair $1"
		n=0
		until grep -qE 'Pairing successful|Failed to pair' "$out" || [ "$n" -ge 56 ]; do
			sleep 0.5
			n=$((n + 1))
		done
	} | ctl 35 --agent NoInputNoOutput >"$out" 2>&1 || true
	rm -f "$out"
}

case "${1:-}" in
up) bt_up ;;
down) bt_down ;;
scan)
	secs="${2:-10}"
	ctl $((secs + 3)) --timeout "$secs" scan on >/dev/null 2>&1 || true
	;;
devices) bt_devices ;;
pair)
	[ -n "${2:-}" ] || exit 2
	bt_pair "$2"
	ctl 10 trust "$2" >/dev/null 2>&1 || true
	ctl 15 connect "$2" >/dev/null 2>&1 || true
	came_up "$2" && { save; exit 0; }
	info="$(ctl 5 info "$2" 2>/dev/null)"
	if printf '%s\n' "$info" | grep -q 00001812- && printf '%s\n' "$info" | grep -q 'Bonded: no'; then
		ctl 10 remove "$2" >/dev/null 2>&1 || true
		exit 3
	fi
	exit 1
	;;
connect)
	[ -n "${2:-}" ] || exit 2
	ctl 15 connect "$2" >/dev/null 2>&1 || true
	came_up "$2"
	;;
disconnect)
	[ -n "${2:-}" ] || exit 2
	ctl 10 disconnect "$2" >/dev/null 2>&1 || true
	;;
forget)
	[ -n "${2:-}" ] || exit 2
	ctl 10 disconnect "$2" >/dev/null 2>&1 || true
	ctl 10 remove "$2" >/dev/null 2>&1 || true
	save forgot
	;;
*)
	echo "usage: slotbt.sh [up|down|scan SECS|devices|pair MAC|connect MAC|disconnect MAC|forget MAC]" >&2
	exit 2
	;;
esac
