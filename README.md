<p align="center">
  <img src="preview.png" alt="LyricsRPC Preview" width="850">
</p>

---

# LyricsRPC
Lekka aplikacja na Windows (Rust + Tauri 2), która odczytuje odtwarzanie ze Spotify przez systemowe Windows SMTC i pokazuje zsynchronizowane teksty piosenek na Twoim profilu Discord — **bez wtyczek i modyfikowania Spotify**.

## Funkcje
- **Teksty na żywo** — wyświetla aktualną linijkę na profilu Discord (dłuższe lub szybsze fragmenty automatycznie układają się w dwie linie pod sobą).
- **Mini Player i Overlay** — pływająca pigułka always-on-top oraz przezroczyste napisy click-through nad grami.
- **Wygodna aplikacja i WebUI** — płynny widok całego tekstu, historia, statystyki, kreator startowy oraz lokalny panel pod **[http://localhost:8999](http://localhost:8999)**.
- **Okładka lub własna grafika** — dokładna okładka ze Spotify w aplikacji, okładka w Discordzie lub własny obrazek/GIF z internetu.
- **Poprawki tekstu i czasu** — ręczne wyszukiwanie i przypinanie tekstu z LRCLIB oraz offset czasowy (`±5 s`).
- **Przydatne dodatki** — Sleep Timer, czarna lista utworów, status pauzy i globalne skróty klawiszowe (domyślnie wyłączone).
- **Lekki dla Twojego PC** — działa cicho w trayu, zużywa mało RAM i CPU, a instalator nie wymaga uprawnień administratora.

## Wymagania
- **Windows 10/11** (64-bit)
- **Spotify** w wersji desktopowej (ze strony spotify.com)
- **Discord** w wersji desktopowej (ze strony discord.com, nie w przeglądarce)
- **Microsoft Edge WebView2** (instalator doinstaluje go automatycznie, jeśli go brakuje)
- **więcej niż 10 IQ, żeby tego używać.** (opcjonalnie)

## Instalacja
1. **Pobierz** najnowszy instalator `LyricsRPC_2.0.0_x64-setup.exe` z zakładki **Releases** (lub wersję portable `LyricsRPC.exe`).
2. Uruchom instalator *(przy ostrzeżeniu SmartScreen kliknij „Więcej informacji” → „Uruchom mimo to”)*.
3. Przy pierwszym uruchomieniu przejdź krótki kreator konfiguracji (m.in. wpisz własne `clientId` z Discord Developer Portal).
4. Odtwórz dowolny utwór na Spotify — tekst pojawi się w aplikacji i na profilu Discorda.

## Zmiana wyglądu
Format statusu i wszystkie opcje zmieniasz w:
- aplikacji — zakładka **Ustawienia**
- przeglądarce — **[http://localhost:8999](http://localhost:8999)**

### Dostępne zmienne:
- `{song_name}` — tytuł utworu
- `{song_author}` — nazwa wykonawcy
- `{album}` — nazwa albumu
- `{lyrics}` — aktualny tekst
- `{lyric_1}` — pierwszy wers

## Odinstalowywanie
Aby usunąć aplikację, wpisy autostartu, skróty i dane użytkownika:
- **Ustawienia Windows → Aplikacje → Zainstalowane aplikacje → LyricsRPC** *(albo `uninstall.exe /S /DELETEAPPDATA`)*.

## FAQ

**1. Co jeśli nie wykrywa Spotify?**
- Upewnij się, że używasz desktopowej aplikacji Spotify i że utwór aktualnie gra. LyricsRPC korzysta z systemowego Windows SMTC i nie wymaga żadnych wtyczek.

**2. Co jeśli status nie pokazuje się na Discordzie?**
- Sprawdź, czy działa desktopowy Discord (nie w przeglądarce), czy masz włączone pokazywanie aktywności w ustawieniach Discorda i poprawne `clientId` w Ustawieniach aplikacji.

**3. Tekst się spóźnia albo nie pasuje do utworu?**
- Ustaw przesunięcie czasu (offset `±5 s`) albo wyszukaj i przypnij inną wersję tekstu w LRCLIB z poziomu aplikacji.

**4. Gdzie zapisywane są ustawienia?**
- W wersji zainstalowanej: `%APPDATA%\com.fallenb0x.lyricsrpc\settings.json`.
- W wersji portable: obok pliku `LyricsRPC.exe`.
