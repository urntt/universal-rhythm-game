import { $, button, el, t } from "./ui.mjs";

// An install offer is optional and single use. A site can still be installable
// through the browser menu without ever delivering an event to this page.
export class Installation {
    #browser;
    #mode;
    #offer;
    #pending;
    #last = "menu";
    #changed;

    constructor(browser, changed) {
        this.#browser = browser;
        this.#changed = changed;
        this.#mode = browser.matchMedia?.("(display-mode: standalone)");
        this.#mode?.addEventListener?.("change", changed);
        browser.addEventListener("beforeinstallprompt", (event) => {
            if (this.#standalone || typeof event.prompt !== "function") return;
            // Defer the browser's prompt to a user gesture on the Offline use page.
            event.preventDefault();
            this.#offer = event;
            changed();
        });
        browser.addEventListener("appinstalled", () => {
            this.#offer = this.#pending = undefined;
            this.#last = "installed";
            changed();
        });
    }

    get #standalone() {
        return this.#mode?.matches || this.#browser.navigator.standalone === true;
    }

    get state() {
        if (this.#standalone) return "standalone";
        if (this.#pending) return "waiting";
        return this.#offer ? "ready" : this.#last;
    }

    async request() {
        if (this.state !== "ready") return;
        const offer = this.#pending = this.#offer;
        this.#offer = undefined;
        this.#changed();
        let outcome;
        try {
            const reply = await offer.prompt();
            outcome = reply?.outcome ?? (await offer.userChoice)?.outcome;
        } catch (error) {
            console.warn("App installation unavailable", error?.name);
        }
        // An appinstalled event can precede settlement of the prompt promise.
        if (this.#pending !== offer) return;
        this.#pending = undefined;
        this.#last = ["accepted", "dismissed"].includes(outcome) ? outcome : "failed";
        this.#changed();
    }
}

let installation;

export function watchInstallation() {
    installation ??= new Installation(window, () => {
        const group = $("installOptions");
        if (group) render(group);
    });
}

function render(group) {
    const state = installation.state;
    const active = group.contains(document.activeElement);
    const menu = t("可在支持的浏览器菜单中安装应用，或从分享菜单添加到主屏幕。",
        "If available, use Install app in the browser menu or Share → Add to Home Screen.");
    const check = t("安装后请从新入口打开，确认所需文件已下载。",
        "After installation, open URG from the new icon and check your downloads.");
    const message = {
        menu: menu + t("", " ") + check,
        ready: check,
        waiting: t("请在浏览器中确认安装。", "Confirm installation in your browser."),
        accepted: t("已确认安装。", "Installation accepted. ") + check,
        installed: t("应用已安装。请从新入口打开，确认所需文件已下载。",
            "App installed. Open URG from the new icon and check your downloads."),
        standalone: t("当前在应用窗口中运行。请在此窗口下载并确认所需的文件。",
            "You are in an app window. Download and check offline files here."),
        dismissed: t("已取消安装。已有下载不受影响。", "Installation cancelled. Your downloads are unchanged."),
        failed: t("无法从此页面安装。", "Could not install from this page. ") + menu,
    }[state];
    group.replaceChildren(el("p", message, "hint"));
    if (state === "ready") group.append(button(t("安装应用", "Install app"), () => installation.request(), "plus"));
    if (active) group.focus({ preventScroll: true });
}

export function installOptions() {
    const group = el("div", undefined, "install-options");
    group.id = "installOptions";
    group.tabIndex = -1;
    group.setAttribute("aria-live", "polite");
    render(group);
    return group;
}
