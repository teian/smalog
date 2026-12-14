## Context

Smalog fragt per Ethernet oder Bluetooth konfigurierte Wechselrichter ab. Die Live-Beobachtungen enthalten AC-Werte und DC-Tracker. Archivimporte und gespeicherte Momentaufnahmen können ebenfalls Messwerte enthalten. Der Dienst berechnet bei konfiguriertem Standort Sonnenauf- und -untergang für das Polling. SQLite und PostgreSQL sind unterstützte Speicher.

## Goals / Non-Goals

**Goals**

- Fehlende Live-Spotdaten und anhaltenden Minderertrag als unterschiedliche Befunde melden.
- Gerätekonfiguration, Live-Beobachtungen und vorhandene Tageslichtberechnung wiederverwenden.
- Polling und Mailversand unabhängig betreiben.

**Non-Goals**

- Automatische Ursachenbestimmung und Überwachung einzelner Strings hinter einem gemeinsam gemessenen MPPT-Eingang.
- Externe Überwachung eines vollständig gestoppten Smalog-Dienstes.

## Decisions

1. **Erwartete Geräte aus der Konfiguration.** Interner Schlüssel aus Transport und konfiguriertem Endpunkt oder konfigurierter Seriennummer. Eine später entdeckte Seriennummer ergänzt die Anzeige. Eine Liste bekannter Datenbankgeräte würde nie erreichte Geräte übersehen und entfernte Geräte weiter überwachen.
2. **Live-Beobachtungen pro fälligem Poll.** Die Auswertung erhält je erwartetem Gerät den Ausgang des aktuellen Erfassungsversuchs und die dabei neu erfassten gültigen Spotfelder. Ein bekannter Transportfehler gilt als verpasster Poll. Ein Datenbankfehler ist ein interner Fehler und kein Beleg für Geräteausfall. Fehlende, gecachte oder aus dem Archiv nachgelieferte Werte dürfen die Erkennung weder zurücksetzen noch einen offenen Vorfall schließen. Ein eigenständiger Test gegen den letzten Datenbankzeitstempel könnte diese Fälle verwechseln.
3. **Produktionsfenster und Hysterese.** Ein explizites lokales Anlagenfenster hat Vorrang. Andernfalls gilt das berechnete Tageslichtfenster mit konfigurierbarer Schonzeit innerhalb von Sonnenauf- und -untergang. Die Wahl ist unabhängig von `poll_at_night`. Für Standorte ohne gültige Sonnenberechnung ist ein lokales Fenster nötig. Zähler beziehen sich auf aufeinanderfolgende fällige Polls im selben Fenster. Nacht und Dienstunterbrechung erzeugen keine verpassten Polls. Offene Vorfälle bleiben bestehen. Separate konfigurierbare Bestätigungszähler für Beginn und Erholung dämpfen kurze Schwankungen.
4. **Wetterbasierter Sollertrag.** Ein Wetterdienst liefert zeitlich aufgelöste Einstrahlungsprognosen für den Anlagenstandort. Smalog speichert je gültigem Zeitraum die zuletzt vor Beginn des Auswertungsfensters ausgestellte verfügbare Prognose mit Ausgabezeit und Gültigkeit. Ein PV-Modell berechnet daraus pro Ziel den erwarteten Energieertrag in Wh aus konfigurierter installierter DC-Nennleistung, Ausrichtung, Neigung und Verlustfaktor. Für AC-Ziele werden die Beiträge der zugehörigen Generatorflächen zusammengeführt und der konfigurierte AC-Leistungsgrenzwert berücksichtigt. Für DC-Ziele zählt die dem Tracker zugeordnete Fläche. Smalog integriert gültige Live-Leistungswerte in denselben abgeschlossenen Zeitfenstern. Größere Messlücken unterbrechen die Auswertung. Nur ausreichend abgedeckte Zeitfenster mit gültiger, hinreichend aktueller Prognose und Mindest-Sollertrag zählen. Mehrere aufeinanderfolgende Fenster unter dem konfigurierten Ist-/Soll-Quotienten bestätigen Minderertrag. Ein höherer Erholungsquotient dämpft Schwankungen. Der Wetterabruf läuft mit Zeitlimit außerhalb des Pollingpfads. Bei fehlender oder veralteter Prognose pausiert die Minderertragsbewertung, bestehende Vorfälle bleiben offen und der Datenlückenmonitor arbeitet bei Aktivierung weiter.
5. **Vorfälle und SMTP-Ausgangswarteschlange.** Zustandswechsel und ausstehende Nachrichten für die konfigurierten Empfänger gemeinsam speichern. Versand läuft außerhalb des Pollingpfads mit Zeitlimit je Versuch, begrenztem Wiederholungsintervall und stabiler Nachrichten-ID je Vorfall, Übergang und Empfänger. Bis zu 50 gleichzeitig fällige Meldungen je Empfänger und Typ gemeinsam versenden und das SMTP-Ergebnis in einer Transaktion für alle Einträge speichern. Neue Alarme erhalten zwei Sekunden Sammelzeit. Entwarnungen sind ohne Sammelwartezeit fällig. Erfolgreiche SMTP-Annahmen je Regel und Empfänger speichern und jeweils 24 Stunden bis zum nächsten Alarm warten. Entwarnungen für zugestellte Alarme werden nach bestätigter Erholung ohne diese Sperre versendet. Während der Wartezeit noch nicht versuchte Folgemeldungen durch den neuesten Zustand ersetzen. Fehlgeschlagene Versuche lösen keine 24-Stunden-Sperre aus. Für denselben Empfänger folgt die Entwarnung auf den zugehörigen Alarm, und Versandfehler eines Empfängers blockieren die anderen Empfänger nicht. Neuer Versuch nach einem Absturz zwischen SMTP-Annahme und Datenbankbestätigung kann eine zweite Zustellung auslösen. Persistente Vorfälle vermeiden bei einem normalen Neustart eine erneute Meldung.

## Risks / Trade-offs

- Unterschiedliche Ausrichtung, Schatten, Abregelung und Schnee können auch bei intakter Hardware Abweichungen erzeugen. Das Modell benötigt standortgerechte Parameter und Schwellen. Lokale Verschattung und Prognosefehler können den Sollertrag verzerren. Die E-Mail nennt die beobachtete Abweichung als Hinweis.
- Ein einzelner Tracker kann mehrere parallel angeschlossene Strings zusammenfassen. Die Meldegranularität folgt der verfügbaren Telemetrie.
- Bei blockiertem oder dauerhaft fehlschlagendem Versand bleiben Nachrichten ausstehend und der Dienst protokolliert den Fehler ohne Zugangsdaten.

## Migration Plan

Datenbankschema additiv für beide Backends erweitern. Beide Prüfungen standardmäßig deaktivieren und getrennte Schalter für fehlende Daten und Minderertrag vorsehen. Wetterdienst und PV-Modellparameter ausschließlich bei aktiver Minderertragsprüfung benötigen. Beispielkonfiguration und Anleitung zeigen SMTP mit verpflichtender TLS-Prüfung, Empfänger, Überwachungszeiten, Wetterquelle und Anlagenparameter. Beim Abschalten Stoppen von Auswertung und Versand sowie Verwerfen ausstehender Nachrichten und Monitorzustände vorsehen. Entfernte oder geänderte Ziele beziehungsweise Regeln verwerfen ihren bisherigen Zustand und noch ausstehende Meldungen.

## Open Questions

Die Umsetzung verwendet die Open-Meteo Single Runs API mit ECMWF IFS. Sie nutzt stündlich gemittelte Einstrahlung auf der konfigurierten Modulfläche, skaliert auf die Nennleistung bei 1000 W/m² und multipliziert mit dem Wirkungsfaktor. Das Ergebnis wird für AC-Ziele pro Stunde auf die konfigurierte AC-Leistung begrenzt. Geeignet sind Stunden mit mindestens 90 % Live-Messabdeckung. Die konkrete Anlage bestimmt Produktionsfenster, Generatorparameter und Schwellen.
