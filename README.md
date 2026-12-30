# LyricsRPC 2.0.0

Desktopowa aplikacja na Windows 10/11 (Rust + Tauri 2), która wyświetla zsynchronizowany tekst aktualnie odtwarzanego utworu ze Spotify na profilu Discord Rich Presence. Odczytuje stan odtwarzania natywnie przez **Windows Media Session (SMTC)** i łączy się z Discordem przez **IPC** — bez wtyczek, rozszerzeń i modyfikowania klienta Spotify.

## Najważniejsze funkcje

- **Zsynchronizowany tekst na Discordzie (`Listening`)**: automatyczne, dynamiczne łączenie wersów w granicach limitów Discorda (≤ 5 aktualizacji na 20 s łącznie z czyszczeniem statusu, ≤ 128 jednostek UTF-16 na pole) oraz automatyczne układanie dwóch linijek tekstu pod sobą pod tytułem i wykonawcą. Licznik limitu przetrwa ponowne połączenie z Discordem; pauza krótsza niż 1,5 s nie czyści statusu, a seria przewinięć wysyła jedną aktualizację.
- **3 edytowalne linie statusu z klikalnymi zmiennymi**: prosta konfiguracja pól **Linia 1** (`name`), **Linia 2** (`details`) i **Linia 3** (`state` + `assets.large_text`) z kafelkami zmiennych `{song_name}`, `{song_author}`, `{album}`, `{lyrics}` i `{lyric_1}`, podglądem karty (`1 wers` / `2 wersy`) oraz przyciskiem przywrócenia domyślnego układu:
  - Linia 1: `{song_name} — {lyrics}`
  - Linia 2: `{song_name} — {song_author}`
  - Linia 3: `{lyrics}`
- **Okno główne z płynnym widokiem tekstu**: przełącznik **Pełny tekst / 1 wers**, płynne przewijanie z rozmyciem zależnym od odległości od aktywnego wersu, animowane kropki w przerwach instrumentalnych, dynamiczne tło barwione kolorami okładki, motyw ciemny i jasny, wybór koloru akcentu, czcionki, rozmiaru tekstu i trybu wydajności (`Auto` / `Smooth` / `Fast`) oraz wspólny dolny pasek sterowania z paskiem postępu i przewijaniem (seek).
- **Mini Player**: kompaktowa pigułka zawsze na wierzchu z okładką, bieżącym wersem i przyciskami sterowania, przyciąganiem do krawędzi ekranu, przygasaniem bez kursora, blokadą pozycji (z działającymi przyciskami sterowania i menu pod prawym przyciskiem myszy) oraz zapamiętywaniem pozycji.
- **Desktop Lyrics Overlay**: przezroczysta nakładka zawsze na wierzchu z trybem click-through dla gier borderless, niezależna od grupowania planera Discorda (zawsze pojedynczy bieżący wers LRC i opcjonalny następny wers bez duplikatów), z regulacją rozmiaru, przezroczystości, wyrównania i pozycji.
- **Kreator pierwszej konfiguracji**: 5-krokowy przewodnik obejmujący sprawdzenie środowiska (Spotify SMTC / Discord IPC), `clientId`, wygląd 3 linii statusu z podglądem, wybór dodatków (autostart, Mini Player, Overlay, skróty) i podsumowanie na żywo.
- **Dokładne okładki**: w aplikacji wyświetlana jest oryginalna okładka z Windows SMTC (`Thumbnail`); dla Discord RPC używane jest punktowane wyszukiwanie publicznych URL HTTPS (Deezer, iTunes, MusicBrainz + Cover Art Archive) z weryfikacją dopasowania tytułu, artysty, albumu, czasu trwania i podobieństwa wizualnego.
- **Ręczne wyszukiwanie w LRCLIB i przypinanie tekstu**: wyszukiwanie dopasowań oraz przypięcie wybranego pliku LRC na stałe do konkretnego utworu (źródła automatyczne: pamięć podręczna, LRCLIB, NetEase Music).
- **Synchronizacja czasowa (offset)**: regulacja ±5 s globalnie oraz oddzielnie dla każdego utworu.
- **Historia odtwarzania i statystyki**: lokalna baza SQLite (zapis po 20 s słuchania), wyszukiwanie po tytule, artyście i tekście, eksport `.lrc` / `.txt` oraz podsumowanie czasu słuchania, top artystów i utworów.
- **Sleep Timer i personalizacja statusu**: wyłączenie odtwarzania przez SMTC Pause po 15 / 30 / 60 min, własnej liczbie minut lub na końcu utworu; blacklist tytułów/artystów; własny tekst w przerwach instrumentalnych; opcjonalny status `⏸ Paused` zamiast czyszczenia obecności.
- **Globalne skróty klawiszowe**: domyślnie wyłączone; bezpieczne domyślne kombinacje dla układu Polski programisty (`Ctrl+Shift+F9` Overlay, `Ctrl+Shift+F10` Mini Player, `Ctrl+Shift+F11` pauza/wznowienie RPC, `Ctrl+Shift+F12` następny utwór) oraz ostrzeżenie przed konfliktami z `Ctrl+Alt+<litera>`.
- **Tray, autostart i pojedyncza instancja**: ikona w zasobniku systemowym z szybkim sterowaniem, opcjonalny cichy autostart z systemem Windows (`--autostart`) zsynchronizowany z Menedżerem zadań oraz blokada uruchamiania wielu instancji.
- **Wbudowany lokalny serwer HTTP/WS** na `settings.port` (domyślnie `8999`).
- **Panel diagnostyki**: podgląd ostatnich logów `TX / ACK / SMTC`, licznik wykorzystanych slotów w oknie 20 s, stan `in_flight`, liczba pominiętych wersów, źródło i wynik dopasowania okładki oraz przyciski odświeżenia i czyszczenia cache okładek.

## Wymagania

- 64-bitowy system **Windows 10** lub **Windows 11**
- Desktopowy klient **Spotify** (odtwarzanie wykrywane przez Windows SMTC)
- Desktopowy klient **Discord** (połączenie przez lokalne IPC)
- **Microsoft Edge WebView2 Runtime** (instalator doinstaluje go automatycznie, jeśli go brakuje)

## Instalacja i odinstalowanie

### Instalator Windows (zalecany)

Pobierz `LyricsRPC_2.0.0_x64-setup.exe` z sekcji **Releases**.

- Instaluje się w trybie `currentUser` — **nie wymaga uprawnień administratora**.
- Tworzy skrót w Menu Start (oraz opcjonalnie na pulpicie) i standardowy wpis w **Ustawienia Windows → Zainstalowane aplikacje**.
- Ponieważ plik binarny nie jest podpisany certyfikatem EV/OV, system Windows SmartScreen może wyświetlić ostrzeżenie przy pierwszym uruchomieniu (wybierz **Więcej informacji → Uruchom mimo to**).

### Wersja portable

Pobierz samodzielne `LyricsRPC.exe` i uruchom je z dowolnego katalogu. Jeśli obok `.exe` (lub w katalogu roboczym) znajduje się `settings.json`, aplikacja zapisuje konfigurację i folder `cache/` lokalnie.

### Czysta deinstalacja

Odinstaluj aplikację przez **Ustawienia Windows → Zainstalowane aplikacje** albo uruchom ciche pełne czyszczenie:

```powershell
uninstall.exe /S /DELETEAPPDATA
```

Deinstalacja zamyka działający proces, usuwa pliki programu i skróty, czyści wpisy autostartu (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` i `StartupApproved\Run`) oraz usuwa dane użytkownika (`settings.json`, cache tekstów, bazę historii i dane WebView2). Aktualizacja i reinstalacja zachowują ustawienia oraz historię.

## Pierwsze uruchomienie i konfiguracja

Przy pierwszym uruchomieniu otworzy się kreator konfiguracji. Własne Application ID możesz utworzyć w Discord Developer Portal (**New Application → General Information → Application ID**) i wkleić w kreatorze lub w **Ustawienia → Discord Rich Presence**.

### Lokalizacja danych (wersja zainstalowana)

- Ustawienia: `%APPDATA%\com.fallenb0x.lyricsrpc\settings.json`
- Cache tekstów, historia SQLite i dane WebView2: `%LOCALAPPDATA%\com.fallenb0x.lyricsrpc\`

Przy pierwszym starcie wersji zainstalowanej istniejący `settings.json` z katalogu roboczego lub obok `LyricsRPC.exe` jest automatycznie migrowany.

### Flagi wiersza poleceń

- `--autostart` / `--minimized` — uruchamia aplikację cicho w zasobniku systemowym bez otwierania okna.

### Przykładowy `settings.json`

Plik odpowiada zawartości [settings.example.json](settings.example.json) (nowe opcjonalne sekcje i pola mają domyślne wartości, więc starsze pliki `settings.json` działają bez zmian):

```json
{
  "port": 8999,
  "openBrowserOnStart": true,
  "minimizeToTray": true,
  "discord": {
    "clientId": "",
    "enabled": true,
    "showTimestamps": true,
    "showAlbumArt": true,
    "customLargeImage": "",
    "format": {
      "name": "{song_name} — {lyrics}",
      "details": "{song_name} — {song_author}",
      "state": "{lyrics}"
    }
  }
}
```

### Wbudowany serwer HTTP/WS

Serwer uruchamia się zawsze na `http://127.0.0.1:<port>` (przeglądarka otwiera się automatycznie tylko gdy `openBrowserOnStart` to `true`):

- Widoki statyczne: `/`, `/style.css`, `/app.js`, `/lyrics_sheet.js`, `/mini.html`, `/mini.css`, `/mini.js`, `/overlay.html`, `/overlay.css`, `/overlay.js`, `/logo.png`, `/logo.ico`
- Status i konfiguracja: `GET /rpc`, `GET /api/status`, `GET/POST /api/config`, `POST /api/settings`, `GET/POST /api/autostart`, `GET /api/diagnostics`
- Sterowanie i synchronizacja: `POST /api/control`, `POST /api/seek`, `POST /api/offset`, `POST /api/sleep`, `POST /api/mini`, `POST /api/overlay`
- Teksty, historia i okładki: `GET /api/lrclib/search`, `POST /api/pin`, `POST /api/unpin`, `GET /api/history`, `GET /api/stats`, `GET /api/export`, `GET /api/artwork`, `POST /api/artwork/refresh`, `POST /api/artwork/clear-cache`
- Zdarzenia na żywo: `GET /ws` (WebSocket)

## Budowanie ze źródeł

Wymagania:
- **Rust** (`rustup default stable-msvc`)
- **Visual Studio C++ Build Tools** (MSVC + Windows SDK)
- **Tauri CLI v2**:
  ```powershell
  cargo install tauri-cli --version "^2" --locked
  ```

Komendy:

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
cargo tauri build --bundles nsis
```

Wygenerowane pliki:
- Portable: `target/release/LyricsRPC.exe`
- Instalator NSIS: `target/release/bundle/nsis/LyricsRPC_2.0.0_x64-setup.exe`

## Struktura projektu

- `src/` — backend Rust:
  - `main.rs`, `lib.rs`, `state.rs` — uruchomienie aplikacji, komendy Tauri, pętla odtwarzania
  - `smtc.rs` — odczyt Windows SMTC, sterowanie odtwarzaniem i lokalny zegar pozycji
  - `discord_ipc.rs` — klient Discord IPC po named pipe
  - `planner.rs`, `presence.rs`, `template.rs` — planer limitów 5/20 s, kontroler obecności i formatowanie szablonów
  - `lyrics.rs`, `sources/` (`lrclib.rs`, `netease.rs`) — parser LRC, cache i źródła tekstów
  - `artwork.rs`, `colors.rs` — wyszukiwanie okładek HTTPS i ekstrakcja palety kolorów
  - `db.rs`, `sleep.rs`, `hotkeys.rs`, `datadir.rs`, `settings.rs`, `log.rs` — SQLite, Sleep Timer, skróty globalne, dane użytkownika, konfiguracja i logi
  - `windows.rs`, `win_geom.rs`, `win_mon.rs`, `tray.rs`, `web.rs` — okna Mini Player / Overlay, geometria monitorów, tray i serwer HTTP/WS
- `ui/` — interfejs (`index.html`, `style.css`, `app.js`, `lyrics_sheet.js`, `mini.*`, `overlay.*`, `logo.*`)
- `capabilities/default.json` — uprawnienia okien i pluginów Tauri 2
- `windows/installer-hooks.nsh` — haki instalatora i czystej deinstalacji NSIS
- `icons/` — ikony aplikacji i instalatora
- `settings.example.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `build.rs` — konfiguracja i definicja buildu

## Ograniczenia

LyricsRPC nie modyfikuje klienta Spotify ani nie korzysta z Spotify Web API, dlatego nie oferuje funkcji wymagających dostępu do wewnętrznych zasobów konta (kolejka „Up next”, polubienia, przełączanie shuffle/repeat, osobna głośność samego Spotify).
