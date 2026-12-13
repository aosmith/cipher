// Update check: once a day, read the version cipher.social publishes and, if
// it is newer than this build, show a banner with a download button. While an
// outdated version is running the banner has no dismiss control and stays on
// screen. The button opens the download page in the system browser through
// tauri-plugin-opener (the deprecated shell open command is broken on Android).
// The published file is untrusted input: the version must parse, the
// only links ever opened are https links on cipher.social or this project's
// GitHub, and everything shown is set as text, never HTML.
//
// Format of https://cipher.social/version.json:
//   { "version": "0.4.3",
//     "downloads": { "page": "https://cipher.social/download.html",
//                    "android": "https://github.com/aosmith/cipher/releases/download/...",
//                    "default": "https://github.com/aosmith/cipher/releases/latest" } }

const UpdateCheck = {
    URL: 'https://cipher.social/version.json',
    CHECK_INTERVAL_MS: 24 * 60 * 60 * 1000,
    STORAGE_KEY: 'cipher.updateCheck',

    // "0.4.10" -> [0, 4, 10]; null for anything that isn't plain x.y.z
    parseVersion(text) {
        const match = /^(\d{1,4})\.(\d{1,4})\.(\d{1,4})$/.exec(String(text || '').trim());
        return match ? match.slice(1).map(Number) : null;
    },

    isNewer(latest, current) {
        const a = this.parseVersion(latest);
        const b = this.parseVersion(current);
        if (!a || !b) return false;
        for (let i = 0; i < 3; i++) {
            if (a[i] !== b[i]) return a[i] > b[i];
        }
        return false;
    },

    // Only ever open our own download locations
    safeDownloadUrl(url) {
        try {
            const u = new URL(url);
            const ours = u.hostname === 'cipher.social' ||
                (u.hostname === 'github.com' && u.pathname.startsWith('/aosmith/cipher/'));
            return u.protocol === 'https:' && ours ? u.href : null;
        } catch {
            return null;
        }
    },

    platform() {
        const ua = navigator.userAgent || '';
        if (/Android/i.test(ua)) return 'android';
        if (/iPhone|iPad|iPod/i.test(ua)) return 'ios';
        if (/Mac/i.test(ua)) return 'macos';
        if (/Win/i.test(ua)) return 'windows';
        return 'linux';
    },

    loadState() {
        try {
            return JSON.parse(localStorage.getItem(this.STORAGE_KEY)) || {};
        } catch {
            return {};
        }
    },

    saveState(state) {
        try {
            localStorage.setItem(this.STORAGE_KEY, JSON.stringify(state));
        } catch {
            // Storage full/unavailable: we just check again next launch
        }
    },

    async run() {
        let current;
        try {
            current = await TauriAPI.invoke('get_app_version');
        } catch (error) {
            console.warn('[UPDATE] Could not read app version:', error);
            return;
        }

        const state = this.loadState();
        if (!state.checkedAt || Date.now() - state.checkedAt > this.CHECK_INTERVAL_MS) {
            try {
                const response = await fetch(this.URL, { cache: 'no-store' });
                if (response.ok) {
                    const info = await response.json();
                    state.latest = this.parseVersion(info.version) ? info.version.trim() : null;
                    const downloads = (info && typeof info.downloads === 'object' && info.downloads) || {};
                    // Prefer the download page (it lists every platform and how to install),
                    // fall back to a direct asset link when the site has no page yet.
                    state.download = this.safeDownloadUrl(downloads.page) ||
                        this.safeDownloadUrl(downloads[this.platform()]) ||
                        this.safeDownloadUrl(downloads.default);
                    state.checkedAt = Date.now();
                    this.saveState(state);
                }
            } catch (error) {
                // Offline or the site is unreachable: try again next launch
                console.warn('[UPDATE] Update check failed:', error);
                return;
            }
        }

        // No dismissed check: an outdated build always shows the banner. A
        // "dismissed" flag left over from older versions is ignored.
        if (state.latest && this.isNewer(state.latest, current)) {
            this.showBanner(state.latest, current, state.download);
        }
    },

    showBanner(latest, current, downloadUrl) {
        if (document.getElementById('updateBanner')) return;
        const banner = document.createElement('div');
        banner.id = 'updateBanner';
        banner.className = 'update-banner';
        banner.setAttribute('role', 'status');

        const text = document.createElement('span');
        text.className = 'update-banner-text';
        text.textContent = `Cipher ${latest} is available (you have ${current}).`;
        banner.appendChild(text);

        if (downloadUrl) {
            const download = document.createElement('button');
            download.className = 'btn btn-primary update-banner-download';
            download.textContent = 'Download';
            download.addEventListener('click', () => {
                TauriAPI.invoke('plugin:opener|open_url', { url: downloadUrl, with: null }).catch((error) => {
                    console.warn('[UPDATE] Could not open download page:', error);
                });
            });
            banner.appendChild(download);
        }

        document.body.appendChild(banner);
    }
};

if (typeof window !== 'undefined') {
    window.UpdateCheck = UpdateCheck;
}
if (typeof module !== 'undefined' && module.exports) {
    module.exports = UpdateCheck;
}
