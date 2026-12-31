"""Run the existing HTTP contract tests unchanged against the native Rust server.

    TEST_DATABASE_URL=postgresql+psycopg://... python -m pytest -q rust/compat

Requires the original backend test dependencies and a local, disposable database.
The legacy fixture creates and drops a random schema per case. SQLx must adopt
that real Alembic schema; every request travels over a loopback TCP socket.
"""
import asyncio
import importlib
import inspect
import os
from pathlib import Path
import re
import signal
import socket
import sys
from urllib.parse import urlencode, urlsplit

import httpx
import pytest
from sqlalchemy import text

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'backend'))
from tests.conftest import db_factory  # noqa: E402,F401

pytestmark = pytest.mark.asyncio

for source in sorted((ROOT / 'backend/tests').glob('test_*.py')):
    if source.stem in {'test_security_regressions', 'test_event_loop', 'test_runtime_contracts'}:
        continue  # ASGI-specific setup; Rust equivalents live in the server crate.
    module = importlib.import_module('tests.' + source.stem)
    for name, case in inspect.getmembers(module, inspect.iscoroutinefunction):
        if name.startswith('test_') and case.__module__ == module.__name__ and 'client' in inspect.signature(case).parameters:
            if name in globals():
                raise RuntimeError('Duplicate test: ' + name)
            globals()[name] = case


@pytest.fixture(scope='session', autouse=True)
def local_only():
    url = urlsplit(os.environ.get('TEST_DATABASE_URL', ''))
    if url.scheme != 'postgresql+psycopg' or url.hostname not in {'127.0.0.1', 'localhost', '::1'} or url.query or url.fragment:
        pytest.fail('Set TEST_DATABASE_URL to a disposable local PostgreSQL URL using postgresql+psycopg://, without query options')


@pytest.fixture
async def client(db_factory):
    async with db_factory() as db:
        schema = await db.scalar(text('select current_schema()'))
    assert re.fullmatch('test_[0-9a-f]{32}', schema)
    database = os.environ['TEST_DATABASE_URL'].replace('postgresql+psycopg://', 'postgresql://', 1)
    with socket.socket() as port_finder:
        port_finder.bind(('127.0.0.1', 0))
        address = f'127.0.0.1:{port_finder.getsockname()[1]}'
    binary = os.environ.get('PF_SERVER_BINARY', ROOT / 'rust/target/debug/pf-server')
    proc = await asyncio.create_subprocess_exec(
        binary, env={
            'DATABASE_URL': database + '?' + urlencode({'options[search_path]': schema}),
            'PF_SERVER_BIND': address, 'RATE_LIMIT_ENABLED': 'false', 'AUTH_MODE': 'demo',
            'RUN_MIGRATIONS_ON_STARTUP': 'true', 'PATH': os.environ.get('PATH', ''),
        },
    )
    try:
        async with httpx.AsyncClient(base_url='http://' + address, timeout=30, trust_env=False) as http:
            async with asyncio.timeout(15):
                while True:
                    if proc.returncode is not None:
                        pytest.fail('Rust server stopped during startup')
                    try:
                        health = await http.get('/api/health/ready')
                        health.raise_for_status()
                        break
                    except httpx.ConnectError:
                        await asyncio.sleep(0.05)
            yield http
    finally:
        if proc.returncode is None:
            proc.send_signal(signal.SIGINT)
            try:
                await asyncio.wait_for(proc.wait(), 5)
            except TimeoutError:
                proc.kill()
                await proc.wait()
