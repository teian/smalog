## 1. Konfiguration und Speicherung

- [x] 1.1 Unabhängige Schalter für fehlende Daten und Minderertrag, SMTP, Produktionsfenster, DC-Kanäle, Wetterquelle, PV-Parameter und Schwellen einführen und über `check-config` validieren.
- [x] 1.2 Additive Migrationen und Speicherzugriffe für aktive Vorfälle und SMTP-Nachrichten je Empfänger in SQLite und PostgreSQL implementieren. Zustandswechsel und Nachrichten gemeinsam speichern.

## 2. Live-Auswertung

- [x] 2.1 Pro fälligem Poll neue Live-Spotwerte und Erfassungsausgänge gegen die konfigurierten Geräte auswerten. Produktionsfenster, Ausfälle vor der ersten Antwort, Dienstunterbrechungen und veraltete Werte berücksichtigen.
- [x] 2.2 Fehlende DC-Trackerwerte bei erreichbarem Wechselrichter erkennen und gültige Nullwerte erhalten.
- [x] 2.3 Wetterprognosen unabhängig vom Polling abrufen und nach Ausgabezeit, Gültigkeit und Verfügbarkeit speichern.
- [x] 2.4 Sollertrag je Ziel modellieren, Ist-Ertrag aus Live-Leistung über gleich lange Zeitfenster integrieren und Minderertrag sowie Erholung mit Mindest-Sollertrag, Messabdeckung und Bestätigungsschwellen auswerten.
- [x] 2.5 Vorfälle und Entwarnungen in die Laufzeit integrieren. Offene Vorfälle nach Neustart fortführen und überholte Zustände sowie ausstehende Nachrichten bei Konfigurationsänderungen verwerfen.

## 3. E-Mail und Einrichtung

- [x] 3.1 Alarm- und Entwarnungstexte mit Anlage, Ziel, Zeit und auslösenden Messwerten erzeugen.
- [x] 3.2 SMTP-Worker mit TLS-Prüfung, Zeitlimit, Wiederholungsversuchen, Zustellreihenfolge und Status pro Empfänger anbinden.
- [x] 3.3 Beispielkonfiguration und Anleitung für Einrichtung, Wetterquelle, Anlagenmodell, Schwellen und verfügbare DC-Messgranularität ergänzen.

## 4. Verifikation

- [x] 4.1 Auswertung mit kontrollierter Uhr und simulierten Polls prüfen. Dabei nie erreichte Geräte, Totalausfall, Nacht, Dienstunterbrechung, Altwerte, fehlende DC-Werte, gültige Nullleistung, geringen Sollertrag, fehlende oder veraltete Prognosen, Minderertrag, Erholung und alle vier Schalterkombinationen abdecken.
- [x] 4.2 Mit SQLite, PostgreSQL und einem SMTP-Testrelay Alarm, Entwarnung, Neustart, Teilerfolg beim Versand und Wiederholungsversuche über den normalen Dienstpfad prüfen.
- [x] 4.3 Die persistente 24-Stunden-Versandgrenze je Regel und Empfänger bei wiederkehrenden Ausfällen, sofortiger Entwarnung, Neustart und SMTP-Wiederholungsversuchen prüfen.
- [x] 4.4 Gleichzeitige Alarme je Empfänger in einer Sammelmail versenden und Gruppierung, Empfängertrennung und Entwarnungen über TLS mit beiden Datenbanken prüfen.
