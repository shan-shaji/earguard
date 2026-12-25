# earguard

> Built using an LLM. Not heavily tested, so run at your own risk.

Notifies you when your headphone volume is high enough to risk hearing damage.
Runs on macOS and Linux. 

    cargo install --path .
    earguard status        # current device and estimated level
    earguard test-notify   # check that notifications appear
    earguard               # monitor in the foreground
    earguard install       # start now and at every login
    earguard uninstall

Linux needs `pactl` (`pulseaudio-utils`) and `notify-send` (`libnotify-bin` on
Debian/Ubuntu). It works with PulseAudio, and with PipeWire via `pipewire-pulse`.

## How the level is estimated

    estimated dB = --max-db + current volume in dB (0 at maximum, negative below)

Software cannot know the real level at your ear. The estimate uses the volume
setting, not the loudness of what is playing, so quiet speech and loud music
read the same. This is a reminder, not a safety device.

Bluetooth headsets apply volume themselves, so on them the slider-to-dB mapping is
an approximation too.

`--max-db` is how loud your headphones are at 100% volume. The default, 100, is
a generic assumption: raise it for louder headphones and you get warned sooner.

The default `--threshold` of 85 dB follows the NIOSH limit of 8 hours a day at
85 dBA, halving for every 3 dB above that. Use 80 to be more cautious.

    earguard install --threshold 80 --max-db 105

## Device detection

Bluetooth outputs count as headphones unless identified as speakers. USB devices
are recognised by name. Correct mistakes with `--exclude "Living Room"` or
`--include "USB DAC"`. Outputs whose volume the OS cannot control are ignored.
Run `earguard --help` for all options.
