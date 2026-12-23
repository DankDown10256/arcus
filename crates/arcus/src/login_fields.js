// What `login.js` and `login_fill.js` both need to know about a page's fields. It goes in front of each of them.
const isInput = (field) => field instanceof HTMLInputElement;
const isShown = (field) => field.isConnected && field.getClientRects().length > 0 && getComputedStyle(field).visibility === "visible";
const isText = (field) => isInput(field) && ["text", "email", "tel"].includes(field.type);
const isPassword = (field) => isInput(field) && field.type === "password";
const isOneTimeCode = (field) => field.autocomplete.includes("one-time-code");
const hints = (field) => `${field.name} ${field.id} ${field.autocomplete}`;

// Its form, or everything around it when the page doesn't use forms.
const around = (field) => [...(field.form?.elements ?? field.getRootNode().querySelectorAll("input"))].filter(isInput);

// The field with the name that goes with a password. Some pages hide it on their second step.
const usernameBefore = (password) => {
    const fields = around(password);
    const before = fields.slice(0, fields.indexOf(password)).filter((field) => isText(field) && !isOneTimeCode(field));
    return before.findLast((field) => field.autocomplete.includes("username")) ?? before.at(-1) ?? null;
};
