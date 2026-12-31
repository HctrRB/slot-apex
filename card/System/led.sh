#!/bin/sh
set -u

PSY="${AGS_PSY:-/sys/class/power_supply/axp2202-battery}"
STATE="${AGS_LED_STATE:-/run/slot-led.state}"
INTERVAL="${AGS_LED_INTERVAL:-30}"
APEX_STATE="${AGS_APEX_STATE:-$(cd "$(dirname "$0")/.." 2>/dev/null && pwd)/Config/apex.state}"

LOW="${AGS_LED_LOW:-15}"
CLEAR="${AGS_LED_CLEAR:-20}"

led_night_off() {
	[ -r "$APEX_STATE" ] && grep -Eq '^[[:space:]]*led_mode=(night|off)[[:space:]]*$' "$APEX_STATE"
}

lid_closed() {
	[ -r "$PSY/hallkey" ] && read -r hall < "$PSY/hallkey" 2>/dev/null && [ "$hall" = 0 ]
}

read_or() {
	if [ -r "$1" ] && read -r val < "$1" 2>/dev/null; then
		printf '%s\n' "$val"
	else
		printf '%s\n' "$2"
	fi
}

green() {
	echo 1 > "$PSY/work_led" 2>/dev/null
	echo 0 > "$PSY/lowpwr_led" 2>/dev/null
}

red() {
	echo 0 > "$PSY/work_led" 2>/dev/null
	echo 1 > "$PSY/lowpwr_led" 2>/dev/null
}

dark() {
	echo 0 > "$PSY/work_led" 2>/dev/null
	echo 0 > "$PSY/lowpwr_led" 2>/dev/null
}

last() { read_or "$STATE" green; }

apply() {
	case "$1" in
	red) red ;;
	dark) dark ;;
	*) green ;;
	esac
	echo "$1" > "$STATE" 2>/dev/null
}

want() {
	was="$1"
	cap="$(read_or "$PSY/capacity" "")"
	status="$(read_or "$PSY/status" "")"
	case "$status" in
	Charging | Full)
		if led_night_off; then echo dark; else echo green; fi
		return
		;;
	esac
	case "$cap" in
	'' | *[!0-9]*)
		if [ "$was" != red ] && led_night_off; then echo dark; else echo "$was"; fi
		return
		;;
	esac
	if [ "$was" = red ]; then
		if [ "$cap" -ge "$CLEAR" ]; then
			if led_night_off; then echo dark; else echo green; fi
		else
			echo red
		fi
	else
		if [ "$cap" -le "$LOW" ]; then
			echo red
		elif led_night_off; then
			echo dark
		else
			echo green
		fi
	fi
}

step() {
	if lid_closed; then
		status="$(read_or "$PSY/status" "")"
		case "$status" in
		Charging | Full)
			if led_night_off; then dark; else green; fi
			;;
		*)
			dark
			;;
		esac
	else
		apply "$(want "$(last)")"
	fi
}

case "${1:-loop}" in
off)
	dark
	;;
once)
	step
	;;
loop)
	while :; do
		step
		sleep "$INTERVAL"
	done
	;;
*)
	echo "usage: led.sh [off|once|loop]" >&2
	exit 2
	;;
esac
