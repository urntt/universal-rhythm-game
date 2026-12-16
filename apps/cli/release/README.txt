urg, the command-line tool of Universal Rhythm Game
https://github.com/urntt/universal-rhythm-game

This is a preview build. Put the urg program (urg.exe on Windows) in a folder on your PATH, then run:

    urg --help
    urg info <chart>
    urg convert <chart> --to rpe -o out/ --report report.html

On macOS the build is not signed yet. If macOS refuses to open it, run this once in the unpacked folder:

    xattr -d com.apple.quarantine urg

urg check-update tells you when a newer version is published. It is the only command that goes online.

The user guide explains every command:
https://github.com/urntt/universal-rhythm-game/blob/main/docs/user-guide.md#english

urg is licensed under MIT OR Apache-2.0, at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt).
THIRD-PARTY-LICENSES.html lists the licenses of the libraries compiled into it.
