#!/bin/sh
# Runs in the test computer's terminal. It takes what is typed, line by line, and leaves the
# proof in /srv/proof, which the container serves on port 8000 for the test to fetch.
#   clip   writes this computer's clipboard to clip.txt
#   copy   puts a known text on this computer's clipboard
#   else   the line is added to typed.txt
OUT=/srv/proof
echo "Remvanta test computer"
echo "Every line typed here is written down."
while IFS= read -r line; do
    case "$line" in
    clip) xclip -o -selection clipboard >"$OUT/clip.txt" 2>/dev/null || echo "(empty)" >"$OUT/clip.txt" ;;
    copy) printf 'copied on the test computer' | xclip -i -selection clipboard ;;
    *) printf '%s\n' "$line" >>"$OUT/typed.txt" ;;
    esac
    echo "ok"
done
