import { AnimatePresence, MotionConfig, motion } from 'motion/react';
import { useEffect, useState } from 'react';
import type { ToolchainId } from './api/toolchains';
import type { PageId } from './components/nav';
import Sidebar from './components/Sidebar';
import TitleBar from './components/TitleBar';
import Doctor from './pages/Doctor';
import GlobalTools from './pages/GlobalTools';
import Home from './pages/Home';
import PlaceholderPage from './pages/pages';
import Settings from './pages/Settings';
import SetupScreen from './pages/setup/SetupScreen';
import Toolchains from './pages/Toolchains';
import NoticeTray from './components/NoticeTray';
import { JobsProvider } from './state/jobs';
import { SetupProvider, useSetup } from './state/setup';
import { ToolchainsProvider } from './state/toolchains';

const WIDE: PageId[] = ['tools', 'home', 'toolchains'];

function Shell() {
  const [page, setPage] = useState<PageId>('home');
  const [toolchainId, setToolchainId] = useState<ToolchainId | null>(null);
  const { state: setup, dismissed } = useSetup();
  // The Set up screen shows on first run, or when asked for; it stays up until its own buttons close it.
  const [setupOpen, setSetupOpen] = useState(false);
  const [leftFirstRun, setLeftFirstRun] = useState(false);
  const firstRun = setup.status === 'ready' && setup.setup.state !== 'ready' && !dismissed && !leftFirstRun;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- keeps setup open after the first run finishes
    if (firstRun) setSetupOpen(true);
  }, [firstRun]);
  const showSetup = firstRun || setupOpen;

  const openToolchain = (id: ToolchainId) => {
    setToolchainId(id);
    navigate('toolchains');
  };
  const navigate = (p: PageId) => {
    setSetupOpen(false);
    setLeftFirstRun(true); // choosing a page instead is the same as "Not now" for this session
    setPage(p);
  };
  const openSetup = () => setSetupOpen(true);
  const closeSetup = () => setSetupOpen(false);

  return (
    <div className="flex h-full flex-col bg-bg">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <Sidebar page={page} onNavigate={navigate} />
        <main className="min-w-0 flex-1 overflow-y-auto">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={showSetup ? 'setup' : page}
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -4 }}
              transition={{ duration: 0.16, ease: 'easeOut' }}
              className={`mx-auto px-10 py-10 ${!showSetup && WIDE.includes(page) ? 'max-w-6xl' : 'max-w-4xl'}`}
            >
              {showSetup ? (
                <SetupScreen onClose={closeSetup} onNotNow={closeSetup} />
              ) : page === 'home' ? (
                <Home onOpenToolchain={openToolchain} onOpenDoctor={() => navigate('doctor')} />
              ) : page === 'toolchains' ? (
                <Toolchains selectedId={toolchainId} onSelect={setToolchainId} />
              ) : page === 'tools' ? (
                <GlobalTools onOpenDoctor={() => navigate('doctor')} />
              ) : page === 'doctor' ? (
                <Doctor onOpenSetup={openSetup} />
              ) : page === 'settings' ? (
                <Settings onOpenSetup={openSetup} />
              ) : (
                <PlaceholderPage id={page} />
              )}
            </motion.div>
          </AnimatePresence>
        </main>
      </div>
    </div>
  );
}

export default function App() {
  return (
    <MotionConfig reducedMotion="user">
      <ToolchainsProvider>
        <SetupProvider>
          <JobsProvider>
            <Shell />
            <NoticeTray />
          </JobsProvider>
        </SetupProvider>
      </ToolchainsProvider>
    </MotionConfig>
  );
}
