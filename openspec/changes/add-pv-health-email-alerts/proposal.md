## Why

Wenn ein konfigurierter Wechselrichter keine Messwerte mehr sendet oder ein Wechselrichter beziehungsweise String deutlich weniger Leistung liefert, kann die Störung bis zur nächsten manuellen Kontrolle unbemerkt bleiben. Smalog soll solche Abweichungen frühzeitig per E-Mail melden und die auslösenden Messwerte benennen.

## What Changes

- Optionale E-Mail-Alarme für fehlende Live-Messungen pro konfiguriertem Wechselrichter, einschließlich Geräten ohne erste erfolgreiche Abfrage.
- Überwachung explizit konfigurierter DC-Kanäle auf fehlende Messwerte und wetterbasierte Ertragsprognose für Wechselrichter und DC-Kanäle. Beide Prüfungen sind unabhängig aktivierbar.
- Überwachungszeiten und konfigurierbare Dauer- und Leistungsschwellen zur Begrenzung von Fehlalarmen bei Nacht, geringer prognostizierter Einstrahlung und kurzen Messlücken.
- Eine Meldung pro bestätigtem Vorfall, eine Entwarnung nach bestätigter Erholung und Wiederholungsversuche bei Versandfehlern.

## Capabilities

### New Capabilities

- `pv-health-email-alerts` — Überwachung von Live-Daten und PV-Leistung mit E-Mail-Benachrichtigungen.

### Modified Capabilities

## Impact

Betroffen sind die TOML-Konfiguration und ihre Validierung, die Live-Erfassung im Smalog-Dienst sowie die Speicherung von Vorfällen und ausstehenden E-Mails in SQLite und PostgreSQL. Die Einrichtung umfasst einen SMTP-Relay, Absender und Empfänger. Für die Minderertragsprüfung kommen ein Wetterprognosedienst und die technischen Anlagendaten der überwachten Ziele hinzu.
