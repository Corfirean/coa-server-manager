import test from "node:test";
import assert from "node:assert/strict";
import { canStartInstall } from "../src/lib/installReady.ts";

test("linux docker install allows empty package when channel requirements loaded", () => {
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: true,
      dockerProblem: null,
      gameData: "/home/tester/game-data",
      pkg: "",
      hasRequirements: true,
    }),
    true,
  );
});

test("linux docker install blocks empty package when requirements have not loaded", () => {
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: true,
      dockerProblem: null,
      gameData: "/home/tester/game-data",
      pkg: "   ",
      hasRequirements: false,
    }),
    false,
  );
});

test("linux docker install allows explicit package even without channel requirements", () => {
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: true,
      dockerProblem: null,
      gameData: "/home/tester/game-data",
      pkg: "https://example.com/linux-server",
      hasRequirements: false,
    }),
    true,
  );
});

test("linux docker install blocks when docker has a problem or game data is blank", () => {
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: true,
      dockerProblem: "docker daemon not running",
      gameData: "/home/tester/game-data",
      pkg: "",
      hasRequirements: true,
    }),
    false,
  );
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: true,
      dockerProblem: null,
      gameData: "  ",
      pkg: "",
      hasRequirements: true,
    }),
    false,
  );
});

test("windows repack install only requires preflight ok", () => {
  assert.equal(
    canStartInstall({
      preOk: true,
      docker: false,
      dockerProblem: null,
      gameData: "",
      pkg: "",
      hasRequirements: false,
    }),
    true,
  );
  assert.equal(
    canStartInstall({
      preOk: false,
      docker: false,
      dockerProblem: null,
      gameData: "",
      pkg: "",
      hasRequirements: true,
    }),
    false,
  );
});
