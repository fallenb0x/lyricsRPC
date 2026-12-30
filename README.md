<p align="center">
  <img src="preview.png" alt="LyricsRPC" width="850">
</p>

# LyricsRPC
Desktopowa aplikacja na Windows napisana w Ruście (Tauri 2). Odczytuje odtwarzanie ze Spotify przez systemowe Windows SMTC i pokazuje aktualny tekst na Twoim profilu Discord — bez wtyczek i modyfikowania klientów.

## Co potrafi
- **Tekst na Discordzie** — synchronizuje linijki na żywo, automatycznie łączy szybsze fragmenty pod limity Discorda i układa je w dwóch wierszach pod sobą.
- **Płynne okno główne** — przewijany cały tekst z rozmyciem i animowanymi kropkami w przerwach (albo tryb 1 wersu), motyw ciemny/jasny, kolory z okładki i sterowanie odtwarzaniem.
- **Mini Player i Overlay** — kompaktowa pigułka zawsze na wierzchu (z blokadą pozycji) oraz przezroczyste napisy click-through nad grami.
- **Okładki i dopasowanie tekstu** — miniatura ze Spotify w aplikacji, wyszukiwanie okładek lub własny link dla Discorda, ręczny wybór tekstu z LRCLIB i offset czasu (±5 s).
- **Historia i dodatki** — lokalna historia z eksportem `.lrc`/`.txt`, statystyki, Sleep Timer, czarna lista utworów, status pauzy i opcjonalne skróty klawiszowe (domyślnie wyłączone).
- **Działa cicho w tle** — ikona w trayu, opcjonalny autostart z Windows i kreator pierwszego uruchomienia.

## Wymagania
- Windows 10/11 (64-bit)
- Desktopowy Spotify i desktopowy Discord (nie w przeglądarce)
- WebView2 *(instalator doinstaluje go sam, jeśli go brakuje)*

## Instalacja
1. Pobierz `LyricsRPC_2.0.0_x64-setup.exe` z zakładki **Releases** (albo portable `LyricsRPC_portable.exe`).
2. Odpal instalator *(nie wymaga uprawnień administratora; przy komunikacie SmartScreen kliknij „Więcej informacji” → „Uruchom mimo to”)*.
3. Przejdź krótki kreator przy pierwszym uruchomieniu (m.in. wpisanie `clientId` z Discord Developer Portal).
4. Włącz dowolny kawałek na Spotify.

## Konfiguracja
Wszystkie opcje (3 linie statusu, wygląd, okładki, offset, Overlay, Mini Player, autostart i diagnostyka) ustawiasz bezpośrednio w oknie aplikacji, w zakładce **Ustawienia**.

**Zmienne do szablonu statusu:**
- `{song_name}` — tytuł utworu
- `{song_author}` — wykonawca
- `{album}` — album
- `{lyrics}` — aktualny tekst
- `{lyric_1}` — pierwszy wers

Plik ustawień zapisuje się w `%APPDATA%\com.fallenb0x.lyricsrpc\settings.json` (w wersji portable: obok `LyricsRPC_portable.exe`).

## Usuwanie
Przez **Ustawienia Windows → Aplikacje → Zainstalowane aplikacje → LyricsRPC** lub poleceniem `uninstall.exe /S /DELETEAPPDATA` — usuwa też wpisy autostartu i zapisane dane.

## Krótkie FAQ
**Discord nie pokazuje statusu.**
Sprawdź, czy działa desktopowa wersja Discorda, masz włączone pokazywanie aktywności i poprawne `clientId` w Ustawieniach.

**Spotify nie jest wykrywany.**
Odpal desktopowe Spotify i puść utwór — aplikacja pobiera dane prosto z systemowego SMTC.

**Tekst się rozjeżdża albo nie pasuje.**
Przesuń timing offsetem (±5 s) lub wyszukaj i przypnij inną wersję tekstu z LRCLIB.
