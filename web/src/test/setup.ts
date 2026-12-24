import "@testing-library/jest-dom/vitest";

// jsdom does not implement scrollTo; TanStack Router calls it on navigation.
window.scrollTo = () => {};
