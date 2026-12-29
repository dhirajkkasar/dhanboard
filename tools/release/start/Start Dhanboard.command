#!/bin/sh
# Double-click to start Dhanboard and open it in your browser.
cd "$(dirname "$0")" || exit 1
echo "Dhanboard is starting. Keep this window open while you use it; close it to stop Dhanboard."
echo
exec ./dhanboard-server --open
