#!/bin/bash
# usage: ci-kicad.sh <folder> [folders of the KiCad source...]
# Puts the libraries, Python and ngspice of KiCad into <folder>/kicad and a sparse source checkout into <folder>/ref/kicad.
set -euo pipefail
version=10.0.8
sha=5652b9ed52fca4aa63ec2ec61c8bfd4fab4f6a2fbfdb441def2972b0e9b2dfc7
source=https://github.com/KiCad/kicad-source-mirror
mkdir -p "$1/ref"
cd "$1"
shift
curl -fsSL --retry 3 -o kicad.exe "$source/releases/download/$version/kicad-$version-x86_64.exe"
echo "$sha  kicad.exe" | sha256sum -c -
"$(command -v 7zz || echo 7z)" x -y -bso0 -bsp0 -okicad kicad.exe COPYRIGHT.txt lib/ngspice share/kicad bin/ngspice.dll bin/zlib1.dll bin/ucrtbase.dll 'bin/python*' 'bin/vcruntime*' 'bin/api-ms-win-*' bin/Lib bin/DLLs bin/scripting '-x!share/kicad/3dmodels' '-x!share/kicad/demos' '-x!bin/Lib/site-packages'
rm kicad.exe
git clone -q --depth 1 --branch "$version" --filter=blob:none --sparse "$source.git" ref/kicad
git -C ref/kicad sparse-checkout set "$@"
