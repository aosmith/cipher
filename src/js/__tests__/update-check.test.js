/**
 * Update check (update-check.js). cipher.social/version.json is untrusted
 * input: only plain x.y.z versions count, only our own https download links
 * are ever opened, and the banner text is never parsed as HTML.
 */

const path = require('path');

const UpdateCheck = require(path.join(__dirname, '..', 'update-check.js'));

describe('version comparison', () => {
    test('newer only when strictly greater, numerically', () => {
        expect(UpdateCheck.isNewer('0.4.3', '0.4.2')).toBe(true);
        expect(UpdateCheck.isNewer('0.5.0', '0.4.9')).toBe(true);
        expect(UpdateCheck.isNewer('0.4.10', '0.4.9')).toBe(true); // not string order
        expect(UpdateCheck.isNewer('0.4.2', '0.4.2')).toBe(false);
        expect(UpdateCheck.isNewer('0.4.1', '0.4.2')).toBe(false);
    });

    test('anything that is not plain x.y.z is ignored', () => {
        for (const bad of ['', '1.0', '1.0.0-beta', 'v1.0.0', '9.9.9<script>', null, undefined, 5]) {
            expect(UpdateCheck.isNewer(bad, '0.0.1')).toBe(false);
        }
    });
});

describe('download links', () => {
    test('our own https locations are allowed', () => {
        const apk = 'https://github.com/aosmith/cipher/releases/download/v0.4.3/Cipher_0.4.3_android.apk';
        expect(UpdateCheck.safeDownloadUrl(apk)).toBe(apk);
        expect(UpdateCheck.safeDownloadUrl('https://cipher.social/#get-started'))
            .toBe('https://cipher.social/#get-started');
    });

    test('anything else is refused', () => {
        for (const bad of [
            'http://github.com/aosmith/cipher/releases',      // not https
            'https://github.com/someone-else/cipher/releases', // other repo
            'https://github.com.evil.example/aosmith/cipher/',
            'https://cipher.social.evil.example/',
            'javascript:alert(1)',
            'file:///etc/passwd',
            'not a url',
            undefined,
        ]) {
            expect(UpdateCheck.safeDownloadUrl(bad)).toBeNull();
        }
    });
});

describe('banner', () => {
    afterEach(() => {
        document.body.innerHTML = '';
        localStorage.clear();
    });

    test('shows the versions as text, not HTML', () => {
        UpdateCheck.showBanner('<img src=x onerror=window.__pwned=1>', '0.4.2', null);
        const banner = document.getElementById('updateBanner');
        expect(banner).not.toBeNull();
        expect(banner.querySelector('img')).toBeNull();
        expect(window.__pwned).toBeUndefined();
    });

    test('banner is not dismissible: no dismiss control at all', () => {
        UpdateCheck.showBanner('0.4.3', '0.4.2', null);
        const banner = document.getElementById('updateBanner');
        expect(banner).not.toBeNull();
        expect(banner.querySelector('.update-banner-dismiss')).toBeNull();
    });

    test('a dismissed flag left over from an older version does not hide the banner', async () => {
        const apk = 'https://github.com/aosmith/cipher/releases/download/v0.4.3/Cipher_0.4.3_android.apk';
        global.TauriAPI = { invoke: jest.fn(() => Promise.resolve('0.4.2')) };
        global.fetch = jest.fn(() => Promise.resolve({
            ok: true,
            json: () => Promise.resolve({ version: '0.4.3', downloads: { android: apk } }),
        }));
        localStorage.setItem(UpdateCheck.STORAGE_KEY, JSON.stringify({
            latest: '0.4.3',
            download: apk,
            dismissed: '0.4.3',       // closed the banner on an older build
            checkedAt: Date.now(),    // fresh enough that no fetch is needed
        }));
        await UpdateCheck.run();
        expect(document.getElementById('updateBanner')).not.toBeNull();
    });

    test('the download page wins over direct asset links', async () => {
        const page = 'https://cipher.social/download.html';
        const apk = 'https://github.com/aosmith/cipher/releases/download/v0.4.3/Cipher_0.4.3_android.apk';
        global.TauriAPI = { invoke: jest.fn(() => Promise.resolve('0.4.2')) };
        global.fetch = jest.fn(() => Promise.resolve({
            ok: true,
            json: () => Promise.resolve({ version: '0.4.3', downloads: { page: page, android: apk } }),
        }));
        localStorage.removeItem(UpdateCheck.STORAGE_KEY);
        await UpdateCheck.run();
        expect(UpdateCheck.loadState().download).toBe(page);
    });

    test('Download opens the page in the system browser via the opener plugin', () => {
        const invoke = jest.fn(() => Promise.resolve(null));
        global.TauriAPI = { invoke };
        const page = 'https://cipher.social/download.html';
        UpdateCheck.showBanner('0.4.3', '0.4.2', page);
        document.querySelector('.update-banner-download').click();
        expect(invoke).toHaveBeenCalledWith('plugin:opener|open_url', { url: page, with: null });
    });
});
