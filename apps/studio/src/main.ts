import "./styles.css";
import { Studio } from "./app";

const root = document.getElementById("app");
if (root) void new Studio(root).start();
