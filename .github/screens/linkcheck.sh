#!/bin/sh
# Every https link in README.md and site/index.html: the HTTP answer, following redirects.
grep -ohE 'https://[^ )"<>`]+' README.md site/index.html | sed 's/#.*//' | sort -u | while read -r u; do
  code=$(curl -s -o /dev/null -w '%{http_code}' -L --max-time 25 -A 'Mozilla/5.0 link check' "$u")
  echo "$code $u"
done
