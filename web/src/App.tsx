import { useQueryClient } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { useState } from "react";

import { createAppRouter } from "./app/router";
import { ThemeProvider } from "./theme/ThemeProvider";

function App() {
  const queryClient = useQueryClient();
  const [router] = useState(() => createAppRouter(queryClient));
  return (
    <ThemeProvider>
      <RouterProvider router={router} />
    </ThemeProvider>
  );
}

export default App;
