#!/bin/sh
# Starts Dhanboard and opens it in your browser. In the file manager: right-click, Run as a Program.
cd "$(dirname "$0")" || exit 1
echo "Dhanboard is starting. Keep this window open while you use it; close it to stop Dhanboard."
echo
exec ./dhanboard-server --open
