// Texts that ship inside the app, readable with no network: the license, the changelog,
// and the notices of the third-party code in the app (made at build time; absent in a
// plain development build, and its row in About is then left out).
import news from "../../../CHANGELOG.md?raw";
import license from "../../../LICENSE?raw";

const made = import.meta.glob("./legal/notices.txt", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const notices = Object.values(made)[0] ?? "";

export { license, news, notices };
