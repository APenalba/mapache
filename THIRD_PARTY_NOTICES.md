# Third-party notices

## Code and documents this project builds on

- **SABRE Plus** (<https://github.com/nicglazkov/highway-radar-sabre-plus>), MIT, © 2026 highway-radar-sabre-plus contributors. `core/src/waze` is a port of its Waze client.
- **waze-stuff** (<https://github.com/michei69/waze-stuff>), MIT, © 2025 michei69. Names of the Waze message fields.
- **maxdash** (<https://github.com/lntvan166/maxdash>), code under MIT, © 2026 lntvan166; protocol notes and test vectors under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). `core/src/link` was written from the notes, adapted to the MT-07, and its tests use two of the vectors.

## Shipped in the app

- **Barlow Semi Condensed**, © 2017 The Barlow Project Authors, SIL Open Font License 1.1: [core/fonts/BarlowSemiCondensed-OFL.txt](core/fonts/BarlowSemiCondensed-OFL.txt).
- **tiny-skia** and **tiny-skia-path**, BSD 3-Clause, and **arrayref**, BSD 2-Clause: see below.
- **UniFFI** (<https://github.com/mozilla/uniffi-rs>), Mozilla Public License 2.0, used unchanged.
- The other Rust crates in the app, with their licences and copyright lines, are in [app/Mapache/Licences.txt](app/Mapache/Licences.txt), which the app shows. `scripts/licences.py` writes it.

## Data

- **OpenStreetMap**, © OpenStreetMap contributors, [Open Database License](https://www.openstreetmap.org/copyright): roads, speed limits, places and part of the cameras. The offline map is a database made from it and is under the same licence. `scripts/build-map.sh` builds it.
- **Default speed limits** of the [OpenStreetMap wiki](https://wiki.openstreetmap.org/wiki/Default_speed_limits), CC BY-SA 2.0, read with the tables of [osm-legal-default-speeds](https://github.com/westnordost/osm-legal-default-speeds) and corrected: `tools/mapper/src/law.csv`.
- **OpenFreeMap** and **OpenMapTiles**: tiles outside the offline map.
- **Fixed cameras of Luxembourg**, Administration des ponts et chaussées, [data.public.lu](https://data.public.lu/en/datasets/pch-emplacement-des-radars-fixes/), CC0.
- **Radars fixos de Catalunya**, Servei Català de Trànsit, Generalitat de Catalunya, [open data](https://analisi.transparenciacatalunya.cat/d/re3y-fftf), free reuse naming the source.
- **Liste des radars fixes en France**, Ministère de l'Intérieur, [data.gouv.fr](https://www.data.gouv.fr/datasets/liste-des-radars-fixes-en-france), Licence Ouverte.

## Licence texts

### MIT

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

### BSD 3-Clause (tiny-skia)

Copyright (c) 2011 Google Inc. All rights reserved.
Copyright (c) 2020 Yevhenii Reizner All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived
    from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

### BSD 2-Clause (arrayref)

Copyright (c) 2015 David Roundy <roundyd@physics.oregonstate.edu>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the
   distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
