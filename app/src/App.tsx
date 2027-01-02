import { AnimatePresence, MotionConfig, motion } from 'motion/react';
import { useCallback, useRef, useState } from 'react';
import type { ToolchainId } from './api/toolchains';
import type { PageId } from './components/nav';
import Sidebar from './components/Sidebar';
import TitleBar from './components/TitleBar';
import DevOptions from './pages/DevOptions';
import { useSandbox } from './pages/devOptions/context';
import DeveloperBar from './pages/devOptions/DeveloperBar';
import Doctor from './pages/Doctor';
import GlobalTools from './pages/GlobalTools';
import Home from './pages/Home';
import MoveWindow from './pages/move/MoveWindow';
import Projects from './pages/Projects';
import Settings from './pages/Settings';
import Toolchains from './pages/Toolchains';
import NoticeTray from './components/NoticeTray';
import { JobsProvider } from './state/jobs';
import { MoveProvider, isSkipped, useMove } from './state/move';
import { SandboxProvider } from './state/sandbox';
import { OpenSettingsContext, SetupProvider } from './state/setup';
import { ToolchainsProvider, useToolchains } from './state/toolchains';
import { UpdatesProvider } from './state/updates';

const WIDE: PageId[] = ['tools', 'home', 'toolchains'];

function Shell() {
  const [page, setPage] = useState<PageId>('home');
  const [toolchainId, setToolchainId] = useState<ToolchainId | null>(null);
  const { state: move, rescan } = useMove();
  // Null until the first scan answers, so Home never flashes before the move window.
  const [windowOpen, setWindowOpen] = useState<boolean | null>(null);
  if (windowOpen === null && move.status === 'ready') {
    setWindowOpen((move.scan?.groups.length ?? 0) > 0 && !isSkipped());
  }
  const { active: developer } = useSandbox();
  const [devOpen, setDevOpen] = useState(false);
  const showDev = developer && devOpen;
  const [browse, setBrowse] = useState(false);

  const main = useRef<HTMLElement>(null);

  const navigate = (p: PageId, toBrowse = false) => {
    setDevOpen(false);
    setPage(p);
    setBrowse(toBrowse);
  };
  const openToolchain = (id: ToolchainId) => {
    setToolchainId(id);
    navigate('toolchains');
  };
  const openWindow = () => {
    void rescan();
    setWindowOpen(true);
  };
  const closeWindow = useCallback(() => setWindowOpen(false), []);
  // The window stays until a scan made after the move is in, so Home never shows what was just removed.
  const { scanning, rescan: rescanToolchains } = useToolchains();
  const [finishing, setFinishing] = useState(false);
  const finishWindow = useCallback(() => {
    setFinishing(true);
    rescanToolchains();
  }, [rescanToolchains]);
  if (finishing && !scanning) {
    setFinishing(false);
    setWindowOpen(false);
    setPage('home');
  }

  if (windowOpen !== false) {
    return (
      <div className="flex h-full flex-col bg-bg">
        <TitleBar />
        {developer && (
          <DeveloperBar toggle={windowOpen ? { open: devOpen, onToggle: () => setDevOpen(!devOpen) } : undefined} />
        )}
        {windowOpen && (
          <main className="flex min-h-0 flex-1 overflow-y-auto">
            {showDev && (
              <div className="mx-auto w-full max-w-4xl px-10 py-10">
                <DevOptions />
              </div>
            )}
            {/* Hidden, not removed, so a look at Dev options does not lose where the user was. */}
            <div hidden={showDev} className="flex min-h-full flex-1 p-6">
              <MoveWindow onClose={closeWindow} onDone={finishWindow} />
            </div>
          </main>
        )}
      </div>
    );
  }

  return (
    <OpenSettingsContext.Provider value={() => navigate('settings')}>
      <div className="flex h-full flex-col bg-bg">
        <TitleBar />
        {developer && <DeveloperBar />}
        <div className="flex min-h-0 flex-1">
          <Sidebar
            page={showDev ? 'dev' : page}
            onNavigate={(p) => navigate(p)}
            devOptions={developer ? { onOpen: () => setDevOpen(true) } : undefined}
          />
          <main ref={main} className="min-w-0 flex-1 overflow-y-auto">
            <AnimatePresence
              mode="wait"
              initial={false}
              onExitComplete={() => {
                if (main.current) main.current.scrollTop = 0; // every screen opens at its top
              }}
            >
              <motion.div
                key={showDev ? 'dev' : page}
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: 'easeOut' }}
                className={`mx-auto px-10 py-10 ${!showDev && WIDE.includes(page) ? 'max-w-6xl' : 'max-w-4xl'}`}
              >
                {showDev ? (
                  <DevOptions />
                ) : page === 'home' ? (
                  <Home
                    onOpenToolchain={openToolchain}
                    onOpenDoctor={() => navigate('doctor')}
                    onFix={openWindow}
                    browse={browse}
                  />
                ) : page === 'toolchains' ? (
                  <Toolchains
                    selectedId={toolchainId}
                    onSelect={setToolchainId}
                    onBrowse={() => navigate('home', true)}
                  />
                ) : page === 'tools' ? (
                  <GlobalTools onOpenDoctor={() => navigate('doctor')} />
                ) : page === 'doctor' ? (
                  <Doctor onOpenSettings={() => navigate('settings')} />
                ) : page === 'settings' ? (
                  <Settings onMove={openWindow} />
                ) : (
                  <Projects />
                )}
              </motion.div>
            </AnimatePresence>
          </main>
        </div>
      </div>
    </OpenSettingsContext.Provider>
  );
}

export default function App() {
  return (
    <MotionConfig reducedMotion="user">
      <ToolchainsProvider>
        <SetupProvider>
          <JobsProvider>
            <MoveProvider>
              <SandboxProvider>
                <UpdatesProvider>
                  <Shell />
                </UpdatesProvider>
              </SandboxProvider>
            </MoveProvider>
            <NoticeTray />
          </JobsProvider>
        </SetupProvider>
      </ToolchainsProvider>
    </MotionConfig>
  );
}
