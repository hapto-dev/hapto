A Hapto instrument: a sine for each note that a MIDI keyboard plays, at a
level in dB, and a bypass. `Poly` gives each note one of its voices, and each
voice renders by its note's `Expression`, in which every bend and tuning a
host sends is already in the pitch. While bypassed the voices go on playing
and are cleared from the output, so a key let go during a bypass is let go
when it ends.

Under `cargo hapto dev` every MIDI input the computer has plays it. The dev
host hands a plugin no MIDI yet, so under `cargo hapto dev --host` it is
silent. Its tests also play it with no host at several block sizes, which
must sound the same.
