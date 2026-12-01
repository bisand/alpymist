#!/bin/sh
# Moves a fetched aport (one in FETCHED in build-packages.sh) to another
# upstream release: its pkgver, and the sha512 of each remote source, taken
# from the files as they download now. Run by hand, or by updates.yml, which
# opens a pull request with the result for a person to read and merge: the
# sums are a pin only because somebody looked (ADR 0031).
#
#   sh ci/bump-aport.sh squint 0.1.14
set -eu

pkg=$1
new=$2
apkbuild="aports/$pkg/APKBUILD"
[ -f "$apkbuild" ] || { echo "no $apkbuild" >&2; exit 1; }

old=$(sed -n 's/^pkgver=//p' "$apkbuild")
[ "$old" != "$new" ] || { echo "$pkg is already $new"; exit 0; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The remote sources as the APKBUILD names them at a version, one
# "filename url" per line. A subshell, so nothing it defines leaks out.
sources() {
	(
		# Only what a source line refers to, not the whole APKBUILD, which
		# reads abuild's variables at the top level.
		eval "$(grep -E '^(pkgname|url)=' "$apkbuild")"
		# shellcheck disable=SC2034 # read by the eval below
		pkgver=$1
		eval "$(awk '/^source="/ { f = 1 } f { print } f && /"$/ && !/^source="$/ { exit }' "$apkbuild")"
		# shellcheck disable=SC2154 # set by that eval
		for s in $source; do
			case $s in
			*::*://*) echo "${s%%::*} ${s#*::}" ;;
			*://*) echo "${s##*/} $s" ;;
			esac
		done
	)
}

sources "$old" > "$work/old"
sources "$new" > "$work/new"
[ -s "$work/new" ] || { echo "$apkbuild has no remote source" >&2; exit 1; }

sed -i.bak "s/^pkgver=$old\$/pkgver=$new/" "$apkbuild"
paste -d' ' "$work/old" "$work/new" | while read -r oldfile _ newfile url; do
	curl -fsSL -o "$work/$newfile" "$url"
	sum=$(sha512sum "$work/$newfile" 2>/dev/null || shasum -a 512 "$work/$newfile")
	sum=${sum%% *}
	grep -q "  $oldfile\$" "$apkbuild" || { echo "no sum for $oldfile in $apkbuild" >&2; exit 1; }
	sed -i.bak "s|^[0-9a-f]\{128\}  $oldfile\$|$sum  $newfile|" "$apkbuild"
	echo "$newfile $sum"
done
rm -f "$apkbuild.bak"
grep -q "^pkgver=$new\$" "$apkbuild"
echo "$pkg $old -> $new"
