import React from "react";
import ReactDOM from "react-dom/client";
import ShowApp from "./show/ShowApp";
import "./styles.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ShowApp />
  </React.StrictMode>,
);
