"""Exercise the shipped Compose installer/updater without a Docker daemon."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
with tempfile.TemporaryDirectory(prefix="aether-lite-deploy-") as temp:
    root = Path(temp)
    for mode in ("postgres", "single-node"):
        fixture = root / mode
        fixture.mkdir()
        for name in ("install.sh", "update.sh", ".env.example", "docker-compose.yml", "docker-compose.single-node.yml"):
            shutil.copyfile(ROOT / name, fixture / name)
        env = {**os.environ, "ADMIN_PASSWORD": "Fixture-secret123"}
        def run(script, *args, success=True):
            result = subprocess.run(["bash", str(fixture / script), *args], env=env, capture_output=True, text=True)
            assert (result.returncode == 0) == success, result.stdout + result.stderr
            return result
        run("install.sh", "--mode", mode, "--no-start")
        config = fixture / ".env"
        before = config.read_bytes()
        assert config.stat().st_mode & 0o077 == 0
        assert b"ghcr.io/yorhal/aether-lite:latest" in before
        for key in ("DB_PASSWORD", "JWT_SECRET_KEY", "ENCRYPTION_KEY"):
            assert re.search(rb"^" + key.encode() + rb"=[A-Za-z0-9_-]{30,}$", before, re.M), key
        run("install.sh", "--mode", mode, "--no-start", success=False)
        assert config.read_bytes() == before
        run("install.sh", "--mode", "sqlite", "--no-start", success=False)
        mock_bin = fixture / "bin"
        mock_bin.mkdir()
        log = fixture / "docker.jsonl"
        docker = mock_bin / "docker"
        docker.write_text("#!/usr/bin/env python3\nimport os,sys,json\nwith open(os.environ['DOCKER_CALL_LOG'],'a') as f: f.write(json.dumps(sys.argv[1:])+'\\n')\nif 'up' in sys.argv and os.environ.get('FAIL_UP') == '1': sys.exit(1)\n")
        docker.chmod(0o755)
        env.update(PATH=str(mock_bin) + os.pathsep + os.environ["PATH"], DOCKER_CALL_LOG=str(log))
        run("update.sh", "--mode", mode, "--prepare")
        calls = [json.loads(line) for line in log.read_text().splitlines()]
        assert any(call[-2:] == ["pull", "app"] for call in calls)
        assert not any("up" in call for call in calls)
        log.write_text("")
        run("update.sh", "--mode", mode, "--force-recreate")
        calls = [json.loads(line) for line in log.read_text().splitlines()]
        up = next(call for call in calls if "up" in call)
        assert "--no-deps" in up and "--force-recreate" in up and up[-1] == "app"
        env["FAIL_UP"] = "1"
        run("update.sh", "--mode", mode, success=False)
        assert config.read_bytes() == before
        run("update.sh", "--mode", "sqlite", success=False)
    for path in (ROOT / ".github/workflows").glob("*.yml"):
        for ref in re.findall(r"uses:\s+([^\s#]+)", path.read_text()):
            if not ref.startswith("./"):
                assert re.search(r"@[0-9a-f]{40}$", ref), (path, ref)
    for name in ("docker-compose.yml", "docker-compose.single-node.yml"):
        text = (ROOT / name).read_text()
        assert "AETHER_DATABASE_DRIVER: postgres" in text
        for image in re.findall(r"image:\s+((?:postgres|redis):[^\s]+)", text):
            assert "@sha256:" in image
print("PASS: Lite install modes, private secrets, no overwrite, app-only updates, failure propagation and supply-chain pins")
