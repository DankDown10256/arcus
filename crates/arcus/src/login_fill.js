// The body of a function given `site`, `username` and `password`, run in the frame whose login field was suggested for.
// The frame may have gone elsewhere meanwhile.
if (location.origin !== site) {
    return;
}
let field = document.activeElement;
while (field?.shadowRoot?.activeElement) {
    field = field.shadowRoot.activeElement;
}
if (!isInput(field)) {
    return;
}
// Around what the page's own scripts put over `value`, so that they notice the change.
const { set } = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
const fill = (input, text) => {
    set.call(input, text);
    input.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertReplacementText" }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
};
const secret = isPassword(field) ? field : around(field).find((other) => isPassword(other) && isShown(other) && !other.autocomplete.includes("new-password"));
const name = secret ? usernameBefore(secret) : isText(field) ? field : null;
if (name && username && isShown(name) && !name.readOnly && !name.disabled && name.value !== username) {
    fill(name, username);
}
if (secret) {
    fill(secret, password);
}
