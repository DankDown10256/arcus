// Runs in every page before its own scripts, and only does something in the Chrome Web Store. The store adds and removes
// extensions through `chrome.webstorePrivate` and `chrome.management`. Chromium answers those with dialogs that need a
// Chrome window, and crashes without one. These take their names first and ask Arcus instead.
if (["chromewebstore.google.com", "chrome.google.com"].includes(location.hostname)) {
    // A prompt is the one thing a page can wait on that Arcus answers. `on_jsdialog` sees the mark and shows none.
    const prompt = window.prompt.bind(window);
    const ask = (what, about) => {
        // The store's old address only leads to the new one, and Arcus doesn't answer it.
        if (location.hostname !== "chromewebstore.google.com") {
            return null;
        }
        try {
            return JSON.parse(prompt("arcus-store:" + JSON.stringify({ what, ...about })));
        } catch {
            return null;
        }
    };
    const list = () => ask("list") ?? [];
    const find = (id) => list().find((extension) => extension.id === id);

    // Chromium's functions take a callback last, or give a promise.
    const answered = (run) => (...given) => {
        const callback = typeof given.at(-1) === "function" ? given.pop() : null;
        const { value, error } = run(...given);
        if (!callback) {
            return error ? Promise.reject(new Error(error)) : Promise.resolve(value);
        }
        setTimeout(() => {
            window.chrome.runtime ??= {};
            if (error) {
                Object.defineProperty(window.chrome.runtime, "lastError", { value: { message: error }, configurable: true });
            }
            try {
                callback(value);
            } finally {
                if (error) {
                    delete window.chrome.runtime.lastError;
                }
            }
        });
    };
    const always = (value) => answered(() => ({ value }));
    const event = () => {
        const listeners = new Set();
        return {
            addListener: (listener) => void listeners.add(listener),
            removeListener: (listener) => void listeners.delete(listener),
            hasListener: (listener) => listeners.has(listener),
            tell: (about) => setTimeout(() => listeners.forEach((listener) => listener(about))),
        };
    };
    const [onInstalled, onUninstalled, onEnabled, onDisabled] = [event(), event(), event(), event()];

    const management = {
        onInstalled,
        onUninstalled,
        onEnabled,
        onDisabled,
        getAll: answered(() => ({ value: list() })),
        get: answered((id) => {
            const value = find(id);
            return value ? { value } : { error: "Failed to find extension with id " + id };
        }),
        uninstall: answered((id) => {
            if (!ask("remove", { id })) {
                return { error: "Canceled" };
            }
            onUninstalled.tell(id);
            return {};
        }),
        setEnabled: answered((id, on) => {
            if (!ask("enable", { id, on: !!on })) {
                return { error: "Canceled" };
            }
            (on ? onEnabled : onDisabled).tell(find(id));
            return {};
        }),
    };
    const webstorePrivate = {
        // Arcus says itself what went wrong, so for the store any no is the person's.
        beginInstallWithManifest3: answered(({ id, localizedName }) => ({
            value: ask("install", { id, name: localizedName ?? "" }) ? "" : "user_cancelled",
        })),
        completeInstall: answered((id) => {
            onInstalled.tell(find(id));
            return {};
        }),
        getExtensionStatus: answered((id) => {
            const extension = find(id);
            return { value: extension ? (extension.enabled ? "enabled" : "disabled") : "installable" };
        }),
        getFullChromeVersion: always({ version_number: "CHROMIUM_VERSION" }),
        isInIncognitoMode: always(false),
        isPendingCustodianApproval: always(false),
        getMV2DeprecationStatus: always("hard_disable"),
        getWebGLStatus: always("webgl_allowed"),
        getReferrerChain: always(""),
        getBrowserLogin: always({ login: "" }),
        getStoreLogin: always(""),
        setStoreLogin: always(),
        getIsLauncherEnabled: always(false),
        shouldShowEnterprisePromotionBanner: always("PROMOTION_TYPE_UNSPECIFIED"),
        logEnterprisePromoShown: always(),
        onEnterprisePromoClick: always(),
    };

    window.chrome ??= {};
    // Without `configurable`, Chromium can't put its own back. It logs "Failed to create API on Chrome object".
    Object.defineProperty(window.chrome, "management", { value: management });
    Object.defineProperty(window.chrome, "webstorePrivate", { value: webstorePrivate });
}
