import Root from "./sheet.svelte";
import Content from "./sheet-content.svelte";
import { Dialog as DialogPrimitive } from "bits-ui";

const Title = DialogPrimitive.Title;
const Description = DialogPrimitive.Description;
const Close = DialogPrimitive.Close;

export { Root, Content, Title, Description, Close };
