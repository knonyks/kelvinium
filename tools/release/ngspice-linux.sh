#!/bin/bash
# usage: ngspice-linux.sh <folder>
# Builds libngspice with the KLU solver, OpenMP and its code models into <folder>/lib.
# NGSPICE_CFLAGS="-O3 -march=native" makes a faster library for this computer only.
set -euo pipefail
version=47
sha=894e649651f1838a14095e5a5439e7d3aa63e87ede14d283173fda4fcdef675f
mkdir -p "$1/lib"
cd "$1"
curl -fsSL --retry 3 -o ngspice.tar.gz "https://downloads.sourceforge.net/project/ngspice/ng-spice-rework/$version/ngspice-$version.tar.gz"
echo "$sha  ngspice.tar.gz" | sha256sum -c -
tar -xzf ngspice.tar.gz
cd "ngspice-$version"
flags=${NGSPICE_CFLAGS:--O2}
./configure --with-ngshared --enable-cider --enable-openmp --disable-debug --disable-dependency-tracking --prefix=/usr/local CFLAGS="$flags" CXXFLAGS="$flags"
make -j"$(nproc)"
make DESTDIR="$PWD/root" install
cp -L root/usr/local/lib/libngspice.so.0 ../lib/
cp -r root/usr/local/lib/ngspice ../lib/
cp -L "$(gcc -print-file-name=libgomp.so.1)" ../lib/
strip --strip-unneeded ../lib/libngspice.so.0 ../lib/ngspice/*.cm
