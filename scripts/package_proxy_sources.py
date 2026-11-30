#!/usr/bin/env python3
"""Package the exact core and downloaded module sources beside its executable."""
from pathlib import Path
import shutil
import sys
import tarfile

source, modules, destination, copying = map(Path, sys.argv[1:])
destination.mkdir(parents=True, exist_ok=True)
shutil.copy2(source / 'LICENSE', destination / 'LICENSE')
shutil.copy2(copying, destination / 'COPYING')
(destination / 'SOURCE.txt').write_text(
    'sing-box-lx v1.14.4-lx.40\n'
    'Upstream: https://github.com/Leadaxe/sing-box-lx\n'
    'Commit: c42925fe59dcbbe275433e9173962fce5f48cc6a\n'
    'Copyright (C) 2022 nekohasekai and contributors; downstream contributors retain their copyrights.\n'
    'The core runs as a separate, unmodified program. No affiliation or endorsement is implied.\n'
    'Complete corresponding source, pinned submodules and downloaded Go dependencies are in source.tar.gz.\n'
    'Dependencies retain their own licenses and notices inside that archive.\n'
    'To rebuild with Go 1.26.10 (golang:1.26.10-trixie):\n'
    '  tar -xzf source.tar.gz\n'
    '  cd source\n'
    '  export GOMODCACHE="$(pwd)/../modules" GOTOOLCHAIN=local GOPROXY=off GOSUMDB=off CGO_ENABLED=0\n'
    '  go build -mod=readonly -trimpath -tags with_utls,with_xhttp,with_purego,badlinkname,tfogo_checklinkname0 '
    '-ldflags "-X github.com/sagernet/sing-box/constant.Version=1.14.4-lx.40 -checklinkname=0 -s -w -buildid=" '
    '-o sing-box ./cmd/sing-box\n'
)


def keep(info):
    parts = Path(info.name).parts
    if '.git' in parts or '__pycache__' in parts:
        return None
    # Expanded module sources and module graph metadata suffice for offline builds.
    if info.name.startswith('modules/cache/download/') and info.name.endswith(('.zip', '.lock')):
        return None
    info.uid = info.gid = 0
    info.uname = info.gname = ''
    return info


with tarfile.open(destination / 'source.tar.gz', 'w:gz') as archive:
    archive.add(source, arcname='source', filter=keep)
    archive.add(modules, arcname='modules', filter=keep)
