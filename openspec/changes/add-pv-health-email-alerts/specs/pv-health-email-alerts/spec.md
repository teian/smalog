## ADDED Requirements

### Requirement: Konfiguration der E-Mail-Überwachung
Smalog SHALL unabhängig schaltbare, standardmäßig deaktivierte Prüfungen auf fehlende Daten und Minderertrag anbieten. Sobald mindestens eine Prüfung aktiv ist, SHALL Smalog Absender, mindestens einen eindeutigen Empfänger und SMTP mit Zertifikatsprüfung validieren. Smalog SHALL die Einstellungen jeder aktiven Prüfung validieren und Wetterdienst, Standort, Anlagenparameter und Ertragsschwellen ausschließlich bei aktiver Minderertragsprüfung voraussetzen. SMTP- und Wetterdienst-Zugangsdaten MUST über die bestehende Umgebungsvariablen-Ersetzung einbindbar sein und in Logs und E-Mails vertraulich bleiben.

#### Scenario: Bestehende Konfiguration
- **WHEN** eine bestehende Konfiguration keine Alarmsektion enthält
- **THEN** startet Smalog ohne Überwachung und ohne SMTP-Verbindung

#### Scenario: Nur fehlende Daten überwachen
- **WHEN** nur die Prüfung auf fehlende Daten aktiv ist
- **THEN** akzeptiert `check-config` eine gültige Konfiguration ohne Wetterdienst oder Anlagenmodell und der Dienst ruft keine Wetterprognosen ab

#### Scenario: Nur Minderertrag überwachen
- **WHEN** nur die Minderertragsprüfung aktiv ist und Live-Messwerte ausbleiben
- **THEN** setzt Smalog die Ertragsbewertung bei unzureichender Messabdeckung aus und erzeugt keinen Alarm für fehlende Daten

### Requirement: Erkennung fehlender Wechselrichterdaten
Smalog SHALL jeden konfigurierten Wechselrichter anhand neuer gültiger Live-Spotwerte überwachen. Wenn während des Produktionsfensters die konfigurierte Anzahl aufeinanderfolgender fälliger Polls ohne neue gültige Live-Spotwerte endet, SHALL Smalog einen Ausfall bestätigen. Werte von anderen Geräten, Archivdaten und gecachte Werte MUST den Zähler unverändert lassen. Normale Leistungswerte von 0 W gelten als vorhandene Messwerte.

#### Scenario: Noch nie erreichter Wechselrichter
- **WHEN** ein per Adresse konfiguriertes Gerät ab Beginn des Produktionsfensters keine Live-Werte liefert und die Ausfallschwelle erreicht wird
- **THEN** meldet Smalog den Ausfall mit dem konfigurierten Gerätenamen und der Adresse, auch wenn noch keine Seriennummer bekannt ist

#### Scenario: Gesamte Anlage ohne Antworten
- **WHEN** während fälliger Polls alle konfigurierten Geräte wegen fehlender Antworten oder Verbindungsfehlern ausfallen
- **THEN** bestätigt Smalog nach Erreichen der Schwelle den Ausfall für jedes betroffene Gerät

#### Scenario: Nacht oder Dienstunterbrechung
- **WHEN** das Produktionsfenster geschlossen ist oder der Smalog-Dienst vorübergehend gestoppt war
- **THEN** zählt Smalog diese Zeit nicht als ausgefallene Polls und offene Vorfälle bleiben bestehen

### Requirement: Erkennung fehlender DC-Trackerdaten
Smalog SHALL das Fehlen gültiger Live-Leistungswerte je explizit überwachtem DC-Tracker erkennen, während der zugehörige Wechselrichter aktuelle Spotdaten liefert. Fehlende Werte und gültige 0 W MUST unterschiedlich ausgewertet werden. Wenn der Wechselrichter keine frischen Spotdaten liefert, SHALL ausschließlich die Geräteprüfung neue Ausfälle für dieses Gerät feststellen.

#### Scenario: Ein DC-Kanal fehlt
- **WHEN** ein Wechselrichter frische Messwerte liefert, aber ein überwachter DC-Tracker in der konfigurierten Anzahl aufeinanderfolgender Polls im Produktionsfenster keinen gültigen Leistungswert liefert
- **THEN** meldet Smalog fehlende Daten für diesen DC-Tracker

### Requirement: Erkennung anhaltenden Minderertrags
Smalog SHALL aus einer vor dem jeweiligen Auswertungsfenster ausgegebenen, ausreichend aktuellen Wetterprognose für den Anlagenstandort und den konfigurierten PV-Parametern einen erwarteten Energieertrag je überwachtem Wechselrichter oder DC-Tracker berechnen. Smalog SHALL den Sollertrag in Wh mit dem aus gültigen Live-Messungen für dasselbe abgeschlossene Fenster abgeleiteten Ist-Ertrag vergleichen. Nur wenn das Fenster ausreichend mit Messungen abgedeckt ist und der Sollertrag den konfigurierten Mindestwert erreicht, SHALL das Fenster für die Bestätigung zählen. Ein Vorfall SHALL bestätigt werden, wenn der Ist-/Soll-Quotient in der konfigurierten Anzahl aufeinanderfolgender geeigneter Fenster unter der Alarmschwelle bleibt. Fehlende, veraltete oder ungeeignete Daten MUST die laufende Bestätigung unterbrechen.

#### Scenario: Wechselrichter oder DC-Tracker bleibt hinter dem Sollertrag zurück
- **WHEN** mehrere aufeinanderfolgende qualifizierte Fenster einen Ist-Ertrag von 0 Wh oder einen Ist-/Soll-Quotienten unter der Alarmschwelle ergeben
- **THEN** meldet Smalog Minderertrag und nennt Ziel, Zeitraum, Ist-Ertrag, prognostizierten Sollertrag und Ausgabezeit der Wetterprognose

#### Scenario: Bewölkung, fehlende Prognose oder Messlücken
- **WHEN** der modellierte Sollertrag unter dem Mindestwert liegt, die Prognose fehlt oder veraltet ist oder das Zeitfenster zu wenige gültige Messungen enthält
- **THEN** bestätigt Smalog anhand dieses Fensters weder Minderertrag noch Erholung und wertet fehlende Daten weiter aus, falls diese Prüfung aktiviert ist

### Requirement: Meldung und Entwarnung je Vorfall
Smalog SHALL je Monitoringziel und Fehlerart beim bestätigten Beginn eine Alarmnachricht und bei bestätigter Erholung eine Entwarnung vormerken. Bei Datenlücken erfordert die Erholung wieder vorhandene Live-Werte in der konfigurierten Anzahl aufeinanderfolgender Polls im Produktionsfenster. Bei Minderertrag erfordert sie das Erreichen des höheren Erholungsquotienten in der konfigurierten Anzahl aufeinanderfolgender geeigneter Ertragsfenster. Nachrichten MUST Anlage, Ziel, Befund, Zeitpunkt und verfügbare Auslöser enthalten. Ein laufender Vorfall MUST über einen Neustart erhalten bleiben.

#### Scenario: Wiederholte fehlerhafte Polls und späterer Rückfall
- **WHEN** eine Störung nach dem Alarm anhält, anschließend bestätigt endet und später erneut bestätigt auftritt
- **THEN** erzeugt Smalog für die erste Störung einen Alarm und eine Entwarnung und eröffnet beim Rückfall einen neuen Vorfall

#### Scenario: Fehlende Daten während eines Minderertragsalarms
- **WHEN** nach einem Minderertragsalarm Messwerte oder Wetterprognosen ausfallen
- **THEN** bleibt der Minderertragsvorfall offen, bis gültige Vergleiche die Erholung bestätigen

### Requirement: Persistenter Versand
Smalog SHALL ausstehende Nachrichten je Empfänger dauerhaft in SQLite und PostgreSQL speichern und SMTP zeitlich begrenzt außerhalb des Pollings ausführen. Smalog SHALL fehlgeschlagene Zustellungen mit Wartezeit erneut versuchen, ohne bereits bestätigte Empfänger erneut einzuplanen. Je Vorfall und Empfänger SHALL der Alarm vor der Entwarnung zugestellt werden. Je Regel und Empfänger SHALL innerhalb von 24 Stunden nach einer bestätigten SMTP-Annahme kein weiterer Alarm versendet werden. Die Sperrfrist SHALL über Neustarts und erneute Störungen derselben Regel hinweg gelten. Eine bestätigte Entwarnung SHALL ohne diese Wartefrist gesendet werden, sobald ein dazugehöriger Alarm zugestellt wurde. Falls ein Alarm wegen der Frist unterdrückt und die Störung bereits wieder behoben wurde, SHALL Smalog keine weitere Entwarnung senden.

#### Scenario: Erneuter Ausfall am selben Tag
- **WHEN** ein Alarm zugestellt wurde und dieselbe Regel innerhalb von 24 Stunden eine Erholung und einen erneuten Ausfall bestätigt
- **THEN** sendet Smalog die erste Entwarnung ohne zusätzliche Wartezeit und hält einen anhaltenden erneuten Ausfall bis zum Ende der Frist zurück

#### Scenario: SMTP-Ausfall und Neustart
- **WHEN** das Relay den Alarm vorübergehend nicht annimmt und Smalog neu startet
- **THEN** arbeitet die Erfassung unabhängig weiter, der Alarm bleibt gespeichert und der Versand wird für ausstehende Empfänger nach der Wartezeit erneut versucht

#### Scenario: Überwachung deaktiviert oder Regel entfernt
- **WHEN** eine Prüfung deaktiviert oder eine Regel entfernt beziehungsweise inhaltlich geändert wird
- **THEN** versendet Smalog keine ausstehenden Nachrichten für die betreffende Überwachung mehr und verwirft den zugehörigen Überwachungszustand. Die jeweils andere aktivierte Prüfung läuft weiter


### Requirement: Sammelmails für gleichzeitige Meldungen
Smalog SHALL gleichzeitig versandbereite Alarme je Empfänger für bis zu 50 Fehlerregeln pro E-Mail bündeln. Neu vorgemerkte Alarme SHALL dafür ein zweisekündiges Sammelfenster erhalten. Versandbereite Entwarnungen SHALL separat gebündelt werden und MUST ohne zusätzliche Sammelwartezeit versandbereit bleiben. Die Sperrfrist und Zustellreihenfolge gelten weiterhin je Fehlerregel und Empfänger. Das SMTP-Ergebnis der Sammelmail SHALL für alle enthaltenen Meldungen gemeinsam gespeichert werden.

#### Scenario: Zwei Wechselrichter fallen gleichzeitig aus
- **WHEN** für denselben Empfänger zwei Wechselrichteralarme innerhalb des Sammelfensters versandbereit werden
- **THEN** erhält dieser Empfänger eine E-Mail mit beiden Wechselrichtern und der jeweilige Alarm wird bei erfolgreicher SMTP-Annahme als zugestellt gespeichert
