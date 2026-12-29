import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ApiError, api, onUnauthenticated, setCsrfToken, signedOutAnyway } from "./api";
import type { AuthState, ServerInfo } from "./api";
import { setAppearance, useTheme } from "./appearance";
import { Avatar } from "./avatar";
import { useLoad } from "./hooks";
import { Icon, Mark } from "./icons";
import { Account } from "./pages/account";
import { Audit } from "./pages/audit";
import { AuthorizeApp } from "./pages/authorize";
import { DeviceDetail } from "./pages/device";
import { Reach } from "./pages/reach";
import { Devices } from "./pages/devices";
import { Groups } from "./pages/groups";
import { OverviewPage } from "./pages/overview";
import { Policies } from "./pages/policies";
import { Readiness } from "./pages/readiness";
import { Sessions } from "./pages/sessions";
import { Settings } from "./pages/settings";
import { AcceptInvitation, FirstTotpSetup, ResetOwner, SignIn, VerifyIdentity } from "./pages/signin";
import { Users } from "./pages/users";
import { match, navigate, useLocation, useTitle } from "./router";
import { Session, displayName, navItems, roleNames, shownNav } from "./session";
import type { SessionContext } from "./session";
import { useSimple } from "./simple";
import { StepUp } from "./stepup";
import { Button, Dialog, Empty, IconButton, Link, Toasts } from "./ui";
import { endInAllTabs } from "./viewer/connection";

export function App() {
  const { path } = useLocation();
  const [info, setInfo] = useState<ServerInfo>();
  const [auth, setAuth] = useState<AuthState | "signed-out">();
  const [failed, setFailed] = useState<ApiError>();

  /** Who is signed in here. Empty when nobody is. */
  const person = useRef("");
  const accept = useCallback((state: AuthState) => {
    person.current = state.user?.id ?? "";
    setCsrfToken(state.csrf_token);
    setAuth(state);
  }, []);
  // The server leaves open what this browser controls, so the page ends it, in every tab.
  const signedOut = useCallback(() => {
    if (person.current) endInAllTabs(person.current);
    person.current = "";
    setCsrfToken(undefined);
    setAuth("signed-out");
  }, []);

  const load = useCallback(async () => {
    setFailed(undefined);
    try {
      setInfo(await api.get<ServerInfo>("/server/info"));
      try {
        accept(await api.get<AuthState>("/me"));
      } catch (e) {
        if (e instanceof ApiError && e.status === 401) setAuth("signed-out");
        else throw e;
      }
    } catch (e) {
      setFailed(e instanceof ApiError ? e : new ApiError(0, "ERROR", "Something went wrong."));
    }
  }, [accept]);

  useEffect(() => {
    onUnauthenticated(signedOut);
    void load();
  }, [load, signedOut]);

  // Signed out only when the server said so. If the request did not get through, the session
  // is still open on the server and this browser still has its cookie: say that, and let the
  // person try again, instead of showing a sign-in page that a reload would walk past.
  const [signOutFailed, setSignOutFailed] = useState(false);
  const [signingOut, setSigningOut] = useState(false);
  const signOut = useCallback(async () => {
    setSigningOut(true);
    try {
      await api.post("/auth/logout");
    } catch (e) {
      if (!signedOutAnyway(e)) {
        setSignOutFailed(true);
        setSigningOut(false);
        return;
      }
    }
    setSigningOut(false);
    setSignOutFailed(false);
    signedOut();
  }, [signedOut]);
  const signOutNote = signOutFailed && (
    <Dialog title="Sign-out could not be confirmed" onClose={() => setSignOutFailed(false)}
      footer={<><Button onClick={() => setSignOutFailed(false)}>Stay signed in</Button><Button variant="primary" busy={signingOut} onClick={() => void signOut()}>Try again</Button></>}>
      <p>Your server did not answer, so you are still signed in on this browser. Try again when the server can be reached. On a shared computer, do not leave before sign-out has worked.</p>
    </Dialog>
  );

  if (path === "/invite") return <AcceptInvitation info={info} />;
  if (path === "/reset") return <ResetOwner info={info} />;
  if (path === "/new-password") return <ResetOwner info={info} byEmail />;
  if (failed) {
    return (
      <main className="auth">
        <div className="panel">
          <Empty icon="alert" title="Cannot reach your server" action={<Button icon="refresh" onClick={() => void load()}>Try again</Button>}>{failed.message}</Empty>
        </div>
      </main>
    );
  }
  if (!info || !auth) return <main className="auth" aria-busy="true"><span className="sr-only">Loading</span></main>;
  if (auth === "signed-out") return <SignIn info={info} onState={accept} />;
  if (auth.status === "mfa_required") return <><VerifyIdentity info={info} onState={accept} onCancel={() => void signOut()} />{signOutNote}</>;
  if (auth.status === "mfa_setup_required") return <><FirstTotpSetup info={info} onDone={() => void load()} onCancel={() => void signOut()} />{signOutNote}</>;
  if (!auth.user) return null;
  return <><Signed info={info} auth={auth} signOut={signOut} refresh={load} />{signOutNote}</>;
}

function Signed({ info, auth, signOut, refresh }: { info: ServerInfo; auth: AuthState; signOut: () => Promise<void>; refresh: () => Promise<void> }) {
  const user = auth.user!;
  const { path } = useLocation();
  // The screen of a computer takes the whole window.
  const screenOf = match("/devices/:id/connect", path);
  const isAdmin = user.role === "owner" || user.role === "admin";
  const { simple, onePerson, showGroups, recheck, unsure } = useSimple(isAdmin);
  // A look that failed is tried again on the next page.
  useEffect(() => {
    if (unsure) recheck();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);
  const context = useMemo<SessionContext>(
    () => ({ user, info, isAdmin, signOut, refresh, simple, onePerson, showGroups, recheck }),
    [user, info, isAdmin, signOut, refresh, simple, onePerson, showGroups, recheck],
  );
  return (
    <Session.Provider value={context}>
      <Toasts>{path === "/authorize" ? <AuthorizeApp /> : screenOf ? <main className="session-window">{user.role === "auditor" ? <NoAccess /> : <Reach id={screenOf.id!} />}</main> : <Shell context={context} />}</Toasts>
      <StepUp />
    </Session.Provider>
  );
}

/** The colour behind each icon of the menu. */
const navTones: Record<string, string> = {
  "/": "blue",
  "/devices": "indigo",
  "/groups": "purple",
  "/sessions": "green",
  "/users": "cyan",
  "/policies": "rose",
  "/audit": "amber",
  "/settings": "slate",
};

function Shell({ context }: { context: SessionContext }) {
  const { path } = useLocation();
  const [navOpen, setNavOpen] = useState(false);
  const theme = useTheme();
  // Looks whether the server still answers, also on a page that loads nothing by itself.
  const answers = useLoad(() => api.get<ServerInfo>("/server/info"), [], 30_000);
  const { user, info } = context;
  const section = "/" + (path.split("/")[1] ?? "");
  const allowed = (to: string) => navItems.some((i) => i.to === to && i.roles.includes(user.role));

  let page: ReactNode;
  let title = "Page not found";
  const device = match("/devices/:id", path);
  // The address the browser viewer had before 0.3.0. Links to it still work.
  const watching = match("/devices/:id/watch", path);
  useEffect(() => {
    if (watching) navigate(`/devices/${watching.id}/connect`, true);
  }, [watching?.id]);
  const routes: [string, string, () => ReactNode][] = [
    ["/", "Overview", () => <OverviewPage />],
    ["/devices", "Devices", () => <Devices />],
    ["/groups", "Groups", () => <Groups />],
    ["/sessions", "Sessions", () => <Sessions />],
    ["/users", "Users", () => <Users />],
    ["/policies", "Policies", () => <Policies />],
    ["/audit", "Audit log", () => <Audit />],
    ["/settings", "Settings", () => <Settings />],
  ];
  const found = routes.find(([to]) => to === path);
  if (found) {
    title = found[1];
    page = allowed(found[0]) ? found[2]() : <NoAccess />;
  } else if (device) {
    title = "Device";
    page = allowed("/devices") ? <DeviceDetail id={device.id!} /> : <NoAccess />;
  } else if (path === "/readiness") {
    title = "Ready to be reached";
    page = context.isAdmin ? <Readiness /> : <NoAccess />;
  } else if (path === "/account") {
    title = "Account";
    page = <Account />;
  } else {
    page = <Empty icon="info" title="Page not found" action={<Link to="/" className="button secondary">Go to Overview</Link>}>There is nothing at this address.</Empty>;
  }
  useTitle(title);

  return (
    <div className={`shell${navOpen ? " nav-open" : ""}`}>
      <button type="button" className="scrim" aria-label="Close menu" onClick={() => setNavOpen(false)} />
      <aside className="sidebar">
        <Link to="/" className="brand" onNavigate={() => setNavOpen(false)}>
          <Mark size={34} />
          <span className="brand-text">
            <span className="brand-name-shell">Remvanta</span>
            <span className="brand-sub">Remote Desktop</span>
          </span>
        </Link>
        <nav className="nav" aria-label="Main">
          {shownNav(user.role, context.simple).map((i) => (
            <Link key={i.to} to={i.to} current={section === i.to || (i.to === "/devices" && section === "/readiness")} onNavigate={() => setNavOpen(false)}>
              <span className={`squircle sm ${navTones[i.to] ?? "slate"}`}><Icon name={i.icon} size={15} /></span>{i.label}
            </Link>
          ))}
        </nav>
        <div className="sidebar-dock">
          <div className="theme-dock" role="group" aria-label="Theme">
            <button type="button" aria-pressed={theme === "light"} onClick={() => setAppearance("light")}><Icon name="sun" size={14} />Daylight</button>
            <button type="button" aria-pressed={theme === "dark"} onClick={() => setAppearance("dark")}><Icon name="moon" size={14} />Midnight</button>
          </div>
          <Link to="/account" className="account-link" current={path === "/account"} onNavigate={() => setNavOpen(false)}>
            <Avatar user={user} />
            <span className="grow">
              <span className="account-name" title={displayName(user)}>{displayName(user)}</span>
              <span className="account-live">{roleNames[user.role]}</span>
            </span>
          </Link>
        </div>
      </aside>
      <div className="main">
        <header className="topbar">
          <IconButton icon="menu" label="Open menu" className="menu-button" onClick={() => setNavOpen(true)} />
          <span>{info.organization}</span><span aria-hidden="true">/</span><span className="topbar-title">{title}</span>
          <span className={`live-pill${answers.error ? " away" : ""}`} role="status">{answers.error ? "Server not reachable" : "Live"}</span>
        </header>
        <main className="content" key={path}>{page}</main>
      </div>
    </div>
  );
}

function NoAccess() {
  return <Empty icon="lock" title="You do not have access" action={<Link to="/" className="button secondary">Back to Overview</Link>}>Your role does not include this page.</Empty>;
}
