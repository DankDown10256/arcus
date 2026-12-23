// Runs in every page before its own scripts, as the body of a function given `tell`. It tells Arcus when the keyboard is
// in a login field and when a login was sent. It is never given a password: `login_fill.js` puts one in, when a person
// picks it.
if (!["http:", "https:"].includes(location.protocol) || self.origin === "null") {
    return;
}
const stringify = JSON.stringify;
const report = (what, about) => tell(stringify({ what, ...about }));

// Fields that were a password once. "Show password" turns them into plain text.
const passwords = new WeakSet();
const wasPassword = (field) => isPassword(field) || passwords.has(field);
const anyPassword = () => [...document.querySelectorAll("input[type=password]")].some(isShown);

const isLogin = (field) => {
    if (!isInput(field) || isOneTimeCode(field)) {
        return false;
    }
    if (wasPassword(field)) {
        return !field.autocomplete.includes("new-password");
    }
    if (!isText(field)) {
        return false;
    }
    if (field.autocomplete.includes("username")) {
        return true;
    }
    const password = around(field).find((other) => wasPassword(other) && isShown(other));
    if (password) {
        return usernameBefore(password) === field;
    }
    // The first of two steps.
    return /user|login|identifier/i.test(hints(field)) || (field.type === "email" && /log-?_?in|sign-?_?in|auth|account|connexion/i.test(location.href));
};

// The lower left corner in the whole page. Null in a frame of another site, which can't know where it is.
const place = (field) => {
    const box = field.getBoundingClientRect();
    let [x, y] = [box.left, box.bottom];
    try {
        for (let here = window; here !== here.top; here = here.parent) {
            const frame = here.frameElement;
            if (!frame) {
                return null;
            }
            const outer = frame.getBoundingClientRect();
            x += outer.left + frame.clientLeft;
            y += outer.top + frame.clientTop;
        }
    } catch {
        return null;
    }
    return [x, y];
};

let last = null; // The last login field typed in.
let suggesting = false;
let sent = false;

const suggest = (field) => {
    if (isLogin(field) && isShown(field)) {
        suggesting = true;
        report("field", { at: place(field) });
    }
};
const leave = () => {
    if (suggesting) {
        suggesting = false;
        report("left");
    }
};

// The password to keep, out of one, two (new, again) or three (old, new, again).
const chosen = (fields) => {
    const typed = fields.filter((field) => wasPassword(field) && field.value);
    const fresh = typed.find((field) => field.autocomplete.includes("new-password"));
    return fresh ?? (typed.length > 1 ? typed[1] : typed[0]) ?? null;
};

let watch = 0;
const attempt = (field) => {
    const password = chosen(around(field));
    const name = password ? usernameBefore(password) : isText(field) ? field : null;
    const username = name?.value.trim() ?? "";
    if (!password && !username) {
        return;
    }
    sent = true;
    report("attempt", { username, password: password?.value ?? "" });
    if (!password) {
        return;
    }
    // Pages that sign in without loading another: it worked once there is no password left to type.
    let looks = 40;
    clearInterval(watch);
    watch = setInterval(() => {
        if (!isShown(password) && !anyPassword()) {
            clearInterval(watch);
            report("settled", { form: false });
        } else if (--looks === 0) {
            clearInterval(watch);
        }
    }, 500);
};

const target = (event) => event.composedPath()[0];
const listen = (name, run) => window.addEventListener(name, (event) => event.isTrusted && run(event), { capture: true, passive: true });

listen("focusin", (event) => {
    const field = target(event);
    if (isPassword(field)) {
        passwords.add(field);
    }
    if (isLogin(field)) {
        last = field;
    }
    suggest(field);
});
listen("focusout", leave);
listen("scroll", leave);
listen("resize", leave);
listen("input", (event) => {
    leave();
    const field = target(event);
    if (isInput(field) && (wasPassword(field) || isLogin(field))) {
        last = field;
    }
});
listen("keydown", (event) => {
    if (event.key === "Escape") {
        leave();
    } else if (event.key === "Enter" && last && target(event) === last) {
        attempt(last);
    }
});
listen("submit", (event) => {
    const field = [...(target(event).elements ?? [])].find((field) => isInput(field) && wasPassword(field) && field.value) ?? (last?.form === target(event) ? last : null);
    if (field) {
        attempt(field);
    }
});
listen("click", (event) => {
    if (target(event) === last) {
        suggest(last);
        return;
    }
    const button = target(event).closest?.("button, input[type=submit], input[type=button], [role=button]");
    const says = button && `${button.textContent} ${button.value ?? ""} ${button.ariaLabel ?? ""} ${button.title}`;
    if (button && last?.isConnected && !/show|hide|forg|cancel|affich|masq|voir|oubli|annul/i.test(says)) {
        attempt(last);
    }
});
window.addEventListener("load", () => {
    // Late enough for pages that build their form themselves.
    setTimeout(() => {
        if (!sent) {
            report("settled", { form: anyPassword() });
        }
    }, 1200);
});
