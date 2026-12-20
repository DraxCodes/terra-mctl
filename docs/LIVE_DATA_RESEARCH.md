# Additional data candidates · 20 December 2026

These are research findings for future integrations. The World Cams rollout does not activate these feeds. The two research tracks excluded existing layers and camera providers. Read probes confirmed access at the time of research. Coverage, freshness and redistribution rights need separate checks before a feed ships.

## Recommended first pilots

| Candidate | What it adds | Integration notes |
|---|---|---|
| [SondeHub](https://github.com/projecthorus/sondehub-infra/blob/main/swagger.yaml) | Live weather balloons climbing above the aircraft layer. Show altitude, temperature and vertical profiles. | Public JSON reads succeeded. Use the stream for updates and retain source attribution. Check share-alike obligations for stored observations. |
| [Digitraffic rail](https://www.digitraffic.fi/en/railway-traffic/) | Train positions alongside Finnish road cameras. [Latest positions](https://rata.digitraffic.fi/api/v1/train-locations/latest/) update within seconds. | Keyless GeoJSON. Send the application identifier and follow [CC BY requirements](https://www.digitraffic.fi/en/terms-of-service/). |
| [IOC sea-level stations](https://www.ioc-sealevelmonitoring.org/) | Coastal tide gauges add local context to buoys, tsunami events and port views. | The [v1 station list](https://www.ioc-sealevelmonitoring.org/service.php?query=stationlist&format=json) was publicly readable. Check v2 credentials and provider-specific attribution. |
| [FAA NAS Status](https://nasstatus.faa.gov/api/airport-status-information) | Airport delays and ground programmes alongside aircraft positions and runway views. | Public XML. Join on airport codes, preserve issue/expiry times and verify redistribution terms. |
| [Energinet](https://www.energidataservice.dk/) and [UK Power Networks](https://ukpowernetworks.opendatasoft.com/explore/dataset/ukpn-live-faults/) | Danish generation and grid exchange, plus distribution faults in parts of England. | Both public JSON reads worked. Keep the coverage regional and display update times. |
| [RIPE RIS Live](https://ris-live.ripe.net/) | Routing changes near existing network outages and datacentres. | One unfiltered test returned roughly 8 MB in four seconds. Filter at the source, summarize at the relay, and review [commercial conditions](https://www.ripe.net/analyse/internet-measurements/routing-information-service-ris/commercial-use). A routing change alone does not establish an outage. |

## Earth, ocean and science

- [EMSC](https://www.seismicportal.eu/fdsn-wsevent.html) adds rapid earthquake reports. Reconcile overlapping origin times and locations with USGS.
- [Sensor.Community](https://sensor.community/) supplies particulate readings. Community sensors need quality flags and database attribution. [Open-Meteo Flood](https://open-meteo.com/en/docs/flood-api) offers modelled river discharge. Its free tier has usage limits.
- [NSIDC Sea Ice Index](https://nsidc.org/data/g02135/versions/4), [NOAA atmospheric trends](https://gml.noaa.gov/ccgg/trends/) and the [Smithsonian weekly volcano report](https://volcano.si.edu/news/WeeklyVolcanoRSS.xml) suit slower environmental timelines. Check Smithsonian use restrictions.
- [JPL fireballs and Sentry](https://ssd-api.jpl.nasa.gov/), [GraceDB](https://gracedb.ligo.org/), [GWOSC](https://gwosc.org/) and [Fink](https://fink-broker.org/) add recorded atmospheric impacts, orbital risk and astronomical events. Display catalogue dates and candidate retractions.
- [iNaturalist](https://api.inaturalist.org/v1/docs/), [GBIF](https://www.gbif.org/), [OBIS](https://obis.org/) and [BirdWeather](https://app.birdweather.com/) add biodiversity observations. Respect individual licences, sensitive-location masking and uncertain reuse conditions.

## Transport, infrastructure and society

- [Entur](https://developer.entur.org/pages-real-time-vehicle), [GBFS](https://github.com/MobilityData/gbfs/blob/master/systems.csv), [Boston MBTA](https://cdn.mbta.com/realtime/VehiclePositions.json) and [TfL line status](https://api.tfl.gov.uk/Line/Mode/tube/Status) add transit, shared mobility and disruption data. Use individual record timestamps to filter stale positions.
- [IMF PortWatch](https://portwatch.imf.org/) gives shipping chokepoint context. Its latest observation was a week behind during testing. [US border wait times](https://bwt.cbp.gov/) require crossing coordinates.
- [ENTSOG](https://transparency.entsog.eu/), [Dutch charging data](https://opendata.ndw.nu/) and [French fuel prices](https://data.economie.gouv.fr/explore/dataset/prix-des-carburants-en-france-flux-instantane-v2/) offer regional infrastructure context. Confirm publishing terms and bandwidth before polling.
- [IFRC GO](https://goadmin.ifrc.org/api/v2/event/) and [WHO reports](https://www.who.int/emergencies/disease-outbreak-news) provide event-driven humanitarian context. [UNHCR](https://api.unhcr.org/) and [World Bank](https://data.worldbank.org/) are slower demographic references. Check licences and distinguish country summaries from event coordinates.
- [Melbourne pedestrian counts](https://data.melbourne.vic.gov.au/explore/dataset/pedestrian-counting-system-past-hour-counts-per-minute/) and [Seattle fire dispatch](https://data.seattle.gov/d/kzjm-xkqj) may support aggregate city activity. Avoid presenting delayed records as current.

The initial probes found stale records in Melbourne parking and ORNL outage data. Several other services needed additional credentials or registration. They are lower priorities than the working public candidates above.
