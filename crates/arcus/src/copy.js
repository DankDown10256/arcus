// Linux only. Runs in every page before its own scripts, as the body of a function given `tell`. What a page copies stays
// in Chromium's own clipboard, since a page without a window doesn't reach the system's. This tells Arcus about it, and
// only once Chromium has allowed the copy.
const { apply } = Reflect;
const { then } = Promise.prototype;
const { getData, setData } = DataTransfer.prototype;
const later = self.setTimeout.bind(self);

// "Copy" buttons that use navigator.clipboard, which only secure pages have.
let watching = false;
const watchClipboard = () => {
    if (watching || !self.Clipboard || !self.ClipboardItem) {
        return;
    }
    watching = true;
    const { writeText, write } = Clipboard.prototype;
    const { getType } = ClipboardItem.prototype;
    const whenDone = (copying, run) => apply(then, copying, [run, () => {}]);

    const tellItem = async (item) => {
        if (item.types.includes("text/plain")) {
            tell("text", await (await apply(getType, item, ["text/plain"])).text());
        } else if (item.types.includes("image/png")) {
            const reader = new FileReader();
            reader.onload = () => tell("image", reader.result);
            reader.readAsDataURL(await apply(getType, item, ["image/png"]));
        }
    };

    Clipboard.prototype.writeText = function (text) {
        const copying = apply(writeText, this, arguments);
        whenDone(copying, () => tell("text", `${text}`));
        return copying;
    };
    Clipboard.prototype.write = function (items) {
        const copying = apply(write, this, arguments);
        whenDone(copying, () => {
            const [item] = items;
            if (item) {
                tellItem(item).catch(() => {});
            }
        });
        return copying;
    };
};
// Chromium adds it a little after this script. It is there once the page gets its first element, before the page's own
// scripts. An empty frame may already have its elements.
new MutationObserver((_, observer) => {
    observer.disconnect();
    watchClipboard();
}).observe(document, { childList: true, subtree: true });
later(watchClipboard);

// Ctrl+C, and buttons that use document.execCommand. A page can put its own text in the event, as Google Docs does. By
// the time all of its listeners have run the event is empty, so the text is noted as it is put in.
let current = null;
DataTransfer.prototype.setData = function (kind, text) {
    const result = apply(setData, this, arguments);
    if (current?.data === this) {
        current.text = apply(getData, this, ["text/plain"]);
    }
    return result;
};

const selected = (event) => {
    const field = event.composedPath()[0];
    const isField = field instanceof HTMLTextAreaElement || field instanceof HTMLInputElement;
    // Some fields, such as the ones for email, don't say what is selected in them.
    return (isField && field.value.slice(field.selectionStart ?? 0, field.selectionEnd ?? 0)) || `${getSelection() ?? ""}`;
};

const copied = (event) => {
    if (!event.isTrusted) {
        return;
    }
    // Read now: the page may remove what is selected as soon as it is copied.
    const [copy, selection] = [{ data: event.clipboardData, text: "" }, selected(event)];
    current = copy;
    later(() => {
        const text = event.defaultPrevented ? copy.text : selection;
        if (text) {
            tell("text", text);
        }
    });
};
window.addEventListener("copy", copied, { capture: true });
window.addEventListener("cut", copied, { capture: true });
