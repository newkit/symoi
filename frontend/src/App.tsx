import { BrowserRouter, Route, Routes } from "react-router-dom";
import { Layout } from "./components/Layout";
import { ToastProvider } from "./components/Toast";
import { StatusPage } from "./pages/StatusPage";
import { ServerDetailPage } from "./pages/server/ServerDetailPage";
import { ServersPage } from "./pages/ServersPage";
import { TasksPage } from "./pages/TasksPage";
import { SettingsPage } from "./pages/SettingsPage";
import { NetAnalysisPage } from "./pages/NetAnalysisPage";
import { EmptyState } from "./components/ui";

export default function App() {
  return (
    <ToastProvider>
      <BrowserRouter>
        <Routes>
          <Route element={<Layout />}>
            <Route index element={<StatusPage />} />
            <Route path="servers" element={<ServersPage />} />
            <Route path="servers/:id" element={<ServerDetailPage />} />
            <Route path="tasks" element={<TasksPage />} />
            <Route path="settings" element={<SettingsPage />} />
            <Route path="network-analysis" element={<NetAnalysisPage />} />
            <Route path="*" element={<EmptyState title="Page not found" />} />
          </Route>
        </Routes>
      </BrowserRouter>
    </ToastProvider>
  );
}
