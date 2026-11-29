import assert from "node:assert/strict";
import test from "node:test";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { LiquidEngine, sass } = require("./liquid");

test("renders Jekyll-style includes with parameters", async () => {
    const engine = new LiquidEngine();

    const includes = {
        "greeting.html": "Hello {{ include.name }}! {{ page.title }}"
    }

    engine.registerPartialLoader(async (name) => {
        return includes[name]
    });

    const result = await engine.render(
        '{% include "greeting.html" name=person %}',
        { person: "Ada", page: { title: "Docs" } },
    );
    assert.equal(result, "Hello Ada! Docs");
});