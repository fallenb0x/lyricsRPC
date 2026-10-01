import { BaseSource, SongLyrics } from "./BaseSource";

interface LyricsResponse {
    id: number;
    name?: string;
    trackName?: string;
    artistName?: string;
    albumName?: string;
    plainLyrics: string | null;
    syncedLyrics: string | null;
}

export class LrcLibSource extends BaseSource {
    private readonly baseUrl = "https://lrclib.net/api";
    private readonly headers = {
        "User-Agent": "LyricsRPC/0.3.0 (https://github.com/fallenb0x/lyricsRPC)"
    };

    public getAppName(): string {
        return "LrcLib";
    }

    public async getLyrics(name: string, artist: string): Promise<SongLyrics> {
        const cleanTitle = this.cleanString(name);
        const cleanArtist = this.cleanArtistString(artist);

        const exactLyrics = await this.tryGet(cleanTitle, cleanArtist);
        if (exactLyrics) return exactLyrics;

        if (name !== cleanTitle || artist !== cleanArtist) {
            const rawExact = await this.tryGet(name, artist);
            if (rawExact) return rawExact;
        }

        const searchLyrics = await this.trySearch(`${cleanTitle} ${cleanArtist}`);
        if (searchLyrics) return searchLyrics;

        throw new Error("No synced lyrics found on LrcLib");
    }

    private cleanString(str: string): string {
        return str
            .replace(/\s*[\(\[][^\)\]]*(feat|ft|remaster|official|version|explicit|deluxe|mix|audio|video|edit)[^\)\]]*[\)\]]/gi, "")
            .replace(/\s*-\s*(remastered|remaster|live|radio edit|deluxe|bonus track).*/gi, "")
            .trim();
    }

    private cleanArtistString(artist: string): string {
        return artist
            .split(",")[0]
            .replace(/\s*(feat\.|ft\.).*/i, "")
            .trim();
    }

    private async tryGet(track: string, artist: string): Promise<SongLyrics | null> {
        try {
            const url = `${this.baseUrl}/get?track_name=${encodeURIComponent(track)}&artist_name=${encodeURIComponent(artist)}`;
            const res = await fetch(url, { headers: this.headers });
            if (res.ok) {
                const json = (await res.json()) as LyricsResponse;
                if (json.syncedLyrics && json.syncedLyrics.trim()) {
                    return this.parseLyrics(json.syncedLyrics);
                }
            }
        } catch {}
        return null;
    }

    private async trySearch(query: string): Promise<SongLyrics | null> {
        try {
            const url = `${this.baseUrl}/search?q=${encodeURIComponent(query)}`;
            const res = await fetch(url, { headers: this.headers });
            if (res.ok) {
                const list = (await res.json()) as LyricsResponse[];
                if (Array.isArray(list)) {
                    const found = list.find((x) => x.syncedLyrics && x.syncedLyrics.trim());
                    if (found && found.syncedLyrics) {
                        return this.parseLyrics(found.syncedLyrics);
                    }
                }
            }
        } catch {}
        return null;
    }

    private parseLyrics(lyrics: string): SongLyrics {
        const result: SongLyrics = { lines: [] };
        const lines = lyrics.split("\n");
        const regexp = /\[(\d\d):(\d\d)(?:\.(\d\d?\d?))?]/g;

        for (const line of lines) {
            if (!line.trim()) continue;

            let match: RegExpExecArray | null;
            regexp.lastIndex = 0;
            const timestamps: number[] = [];

            while ((match = regexp.exec(line)) !== null) {
                const min = parseInt(match[1]);
                const sec = parseInt(match[2]);
                const rawMs = match[3] || "0";
                const ms = parseInt(rawMs.padEnd(3, "0").slice(0, 3));
                timestamps.push((min * 60 + sec) * 1000 + ms);
            }

            const text = line.replace(regexp, "").trim();
            if (timestamps.length > 0 && text) {
                for (const t of timestamps) {
                    result.lines.push({ time: t, text });
                }
            }
        }

        result.lines.sort((a, b) => a.time - b.time);
        return result;
    }
}
