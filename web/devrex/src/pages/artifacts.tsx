import type { JSX } from "preact";
import { useEffect } from "preact/hooks";
import { usePart, useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { Head, Page, ShapeHead } from "../ui/kit.tsx";
import { ListShape } from "./history.tsx";

/** The plans and other docs of the agents and the user, kept on devbox. */
export function Artifacts(): JSX.Element {
  const { backend } = useUi();
  const docs = usePart((s) => s.docs);
  useEffect(() => {
    backend.need("docs");
  }, []);
  return (
    <Page
      ready={docs !== undefined}
      shape={
        <>
          <ShapeHead />
          <ListShape />
        </>
      }
    >
      <Head title="Artifacts" />
      <div class="emp it">
        <Mech clip="watch" />
        <h2>No docs yet</h2>
        <p>Ask any agent for a plan. Everything written lands here.</p>
      </div>
    </Page>
  );
}
