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

    test('dismissing hides that version until a newer one ships', () => {
        UpdateCheck.showBanner('0.4.3', '0.4.2', null);
        document.querySelector('.update-banner-dismiss').click();
        expect(document.getElementById('updateBanner')).toBeNull();
        expect(UpdateCheck.loadState().dismissed).toBe('0.4.3');
    });
});
