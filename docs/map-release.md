The offline map of the world that Mapache reads: roads with their speed limits, towns, water, woods, places and fixed cameras. The app fetches from here the ground around the rider and the regions chosen in its settings. Each part of the world is built again every month.

- `index.json` lists the areas in use, with the date of each one.
- `regions.json` lists the countries and regions the app can download.
- Each `.map` file is an area: a table of its blocks, some 50 km a side, and then the blocks.

The number in the name of the release is the format of the files. The release `map` is for versions of the app up to 0.5.1.

**Licence:** the files are a database made from OpenStreetMap, available under the [Open Database Licence](https://opendatacommons.org/licenses/odbl/1-0/).

**Sources**

- Roads, areas, places and cameras: © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), ODbL, through the extracts of [Geofabrik](https://download.geofabrik.de).
- Limits where the map has no sign: [Default speed limits](https://wiki.openstreetmap.org/wiki/Default_speed_limits) of the OpenStreetMap wiki, CC BY-SA 2.0, with corrections. They are what the law usually says, and may be wrong.
- Official cameras, where an open list exists:
  - Luxembourg: [Administration des Ponts et Chaussées](https://data.public.lu/en/datasets/pch-emplacement-des-radars-fixes/), CC0.
  - France: [Ministère de l'Intérieur](https://www.data.gouv.fr/datasets/liste-des-radars-fixes-en-france), Licence Ouverte 2.0.
  - Catalonia: [Servei Català de Trànsit](https://transit.gencat.cat), Generalitat de Catalunya.
- Everywhere else the cameras are those volunteers have added to OpenStreetMap, so some are missing.

Signs on the road always come first.
