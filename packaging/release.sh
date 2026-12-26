#!/usr/bin/env bash
set -euo pipefail

tag=${CI_COMMIT_TAG:?missing release tag}
if [[ ! $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a stable tag like v0.1.0" >&2
    exit 1
fi
version=${tag#v}
repo=xxanqw/spotvoreny
name=spotvoreny-$version-x86_64
archive=$name.tar.gz
pkg=spotvoreny-bin-$version-1-x86_64.pkg.tar.zst
dist=$PWD/dist
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

recipe() {
    local sum
    sum=$(sha256sum "$dist/$archive")
    sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/${sum%% *}/g" \
        packaging/aur/PKGBUILD.in > "$tmp/PKGBUILD"
}

# makepkg must run unprivileged, even in a disposable CI container.
as_builder() {
    if (( EUID == 0 )); then
        chown nobody "$tmp"
        (cd "$tmp" && runuser -u nobody -- env HOME="$tmp" makepkg "$@")
    else
        (cd "$tmp" && makepkg "$@")
    fi
}

bundle() {
    local tree="$dist/$name/usr"
    install -Dm755 target/release/spotvoreny "$tree/bin/spotvoreny"
    install -Dm644 assets/spotvoreny.desktop "$tree/share/applications/spotvoreny.desktop"
    install -Dm644 assets/Spotvoreny.svg "$tree/share/icons/hicolor/scalable/apps/spotvoreny.svg"
    for size in 16 22 24 32 48 64 96 128 256 512; do
        local icons="$tree/share/icons/hicolor/${size}x$size/apps"
        mkdir -p "$icons"
        rsvg-convert -w "$size" -h "$size" assets/Spotvoreny.svg -o "$icons/spotvoreny.png"
    done
    install -Dm644 -t "$tree/share/licenses/spotvoreny-bin" LICENSE LICENSE-input assets/OFL.txt locales/LICENSE-UNICODE
    tar -C "$dist" -czf "$dist/$archive" "$name"
    recipe
    cp "$dist/$archive" "$tmp/"
    as_builder --nodeps --noconfirm
    cp "$tmp/$pkg" "$dist/"
    (cd "$dist" && sha256sum "$archive" "$pkg" > SHA256SUMS)
}

github() {
    export GH_REPO=$repo
    [[ $(gh api "repos/$repo/commits/$tag" --jq .sha) == "${CI_COMMIT_SHA:?}" ]]
    if ! draft=$(gh release view "$tag" --json isDraft --jq .isDraft); then
        gh release create "$tag" --verify-tag --draft --title "Spotvoreny $tag" \
            --notes "Arch Linux x86_64 · Install with sudo pacman -U ./$pkg or use spotvoreny-bin from the AUR."
        draft=true
    fi
    if [[ $draft == true ]]; then
        gh release upload "$tag" "$dist/$archive" "$dist/$pkg" "$dist/SHA256SUMS" --clobber
        gh release edit "$tag" --draft=false
    fi
    # Retrying the AUR step must use the published bytes, even after a rebuild.
    gh release download "$tag" --pattern "$archive" --pattern SHA256SUMS --dir "$tmp"
    (cd "$tmp" && sha256sum --check --ignore-missing SHA256SUMS)
    cp "$tmp/$archive" "$dist/"
}

aur() {
    export -n AUR_SSH_KEY
    recipe
    as_builder --printsrcinfo > "$dist/.SRCINFO"
    # Keep the key away from makepkg and out of the shared workspace.
    auth=$(mktemp -d)
    trap 'rm -rf "$tmp" "$auth"' EXIT
    chmod 700 "$auth"
    (umask 077; printf '%s\n' "${AUR_SSH_KEY:?}" > "$auth/key")
    unset AUR_SSH_KEY
    export GIT_SSH_COMMAND="ssh -F /dev/null -i $auth/key -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$PWD/packaging/aur/known_hosts"
    git clone ssh://aur@aur.archlinux.org/spotvoreny-bin.git "$auth/repo"
    local old
    if [[ -f $auth/repo/.SRCINFO ]]; then
        old=$(awk '$1 == "pkgver" {print $3; exit}' "$auth/repo/.SRCINFO")
        if (( $(vercmp "$old" "$version") > 0 )); then
            echo "Skipping older release $tag"
            return
        fi
    fi
    cp "$tmp/PKGBUILD" "$dist/.SRCINFO" "$auth/repo/"
    cd "$auth/repo"
    git add PKGBUILD .SRCINFO
    if ! git diff --cached --quiet; then
        git -c user.name=xxanqw -c user.email=70416831+xxanqw@users.noreply.github.com \
            commit -m "Update spotvoreny-bin to $version"
        git push origin HEAD:master
    fi
}

case ${1:-} in
    build)
        [[ $(uname -m) == x86_64 ]]
        if [[ $(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml) != "$version" ]]; then
            echo "Cargo.toml version does not match $tag" >&2
            exit 1
        fi
        CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked -j "${CARGO_BUILD_JOBS:-2}"
        bundle
        ;;
    github) github ;;
    aur) aur ;;
    *) echo "Expected build, github or aur" >&2; exit 1 ;;
esac
