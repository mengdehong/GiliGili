import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, urlopen
from xml.etree import ElementTree
from zipfile import BadZipFile, ZipFile

PRODUCT_ID = "9NWJWFPPWDZQ"
MSIX_NAME = "giligili-windows-x64.msix"
STORE_API = "https://manage.devcenter.microsoft.com"
MANIFEST_IDENTITY = "{http://schemas.microsoft.com/appx/manifest/foundation/windows10}Identity"
MANIFEST_TEMPLATE = Path(__file__).resolve().parents[1] / "windows" / "AppxManifest.xml"


def gh_json(endpoint, *options):
    return json.loads(subprocess.check_output(["gh", "api", endpoint, *options]))


def fetch_build_package(repository, branch, run_id, destination, *, expected_attempt=None):
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("Enter a numeric Release builds run ID.")

    endpoint = f"repos/{repository}/actions/runs/{run_id}"
    run = gh_json(endpoint)
    commit = run["head_sha"]
    if (
        run["path"] != ".github/workflows/release.yml"
        or run["event"] != "workflow_dispatch"
        or run["status"] != "completed"
        or run["conclusion"] != "success"
        or run["head_branch"] != branch
        or run["head_repository"]["full_name"] != repository
        or not re.fullmatch(r"[0-9a-f]{40}", commit)
    ):
        raise ValueError(f"Run {run_id} is not a successful Release builds run from {branch}.")

    if expected_attempt is not None and run["run_attempt"] != expected_attempt:
        raise ValueError(f"Run {run_id} is no longer at expected attempt {expected_attempt}.")

    pages = gh_json(f"{endpoint}/artifacts?per_page=100", "--paginate", "--slurp")
    artifacts = [
        artifact for page in pages for artifact in page["artifacts"] if artifact["name"] == MSIX_NAME
    ]
    if len(artifacts) != 1 or artifacts[0]["expired"] is not False:
        raise ValueError(f"Run {run_id} lacks exactly one unexpired {MSIX_NAME} artifact.")
    artifact = artifacts[0]
    digest = artifact["digest"]
    if not digest or not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        raise ValueError(f"Run {run_id} has a missing or invalid artifact checksum.")

    with destination.open("xb") as output:
        subprocess.run(
            ["gh", "api", f"repos/{repository}/actions/artifacts/{artifact['id']}/zip"],
            stdout=output,
            check=True,
        )
    with destination.open("rb") as package:
        actual_digest = hashlib.file_digest(package, "sha256").hexdigest()
    if destination.stat().st_size != artifact["size_in_bytes"] or digest != f"sha256:{actual_digest}":
        raise ValueError(f"Size or SHA-256 mismatch for {MSIX_NAME}.")

    latest_run = gh_json(endpoint)
    if (
        latest_run["run_attempt"] != run["run_attempt"]
        or latest_run["status"] != "completed"
        or latest_run["conclusion"] != "success"
    ):
        raise ValueError(f"Run {run_id} was rerun while downloading its package.")

    cargo_manifest = subprocess.check_output(
        [
            "gh", "api", f"repos/{repository}/contents/Cargo.toml?ref={commit}",
            "-H", "Accept: application/vnd.github.raw+json",
        ],
        encoding="utf-8",
    )
    version = tomllib.loads(cargo_manifest)["workspace"]["package"]["version"]
    major, minor, patch = map(int, version.split("-", 1)[0].split("+", 1)[0].split("."))
    return (major + 1, minor, patch, 0)


def verify_manifest(package_path, template, version):
    with ZipFile(package_path) as package:
        if "AppxSignature.p7x" in package.namelist():
            raise ValueError("The Store package should be unsigned.")
        identity = ElementTree.fromstring(package.read("AppxManifest.xml")).find(MANIFEST_IDENTITY)
    expected = template.attrib | {"Version": ".".join(map(str, version))}
    if identity is None or identity.attrib != expected:
        raise ValueError("MSIX identity, architecture, or version does not match the build.")


def request_store(request, context, *, read_json=True, timeout=30):
    try:
        with urlopen(request, timeout=timeout) as response:
            if read_json:
                return json.load(response)
    except HTTPError as error:
        raise ValueError(f"{context} failed with HTTP {error.code}.") from None
    except URLError:
        raise ValueError(f"{context} could not connect.") from None


def store_headers():
    credentials = {
        "grant_type": "client_credentials",
        "client_id": os.environ["AZURE_AD_APPLICATION_CLIENT_ID"],
        "client_secret": os.environ["AZURE_AD_APPLICATION_SECRET"],
        "resource": STORE_API,
    }
    url = f"https://login.microsoftonline.com/{os.environ['AZURE_AD_TENANT_ID']}/oauth2/token"
    response = request_store(
        Request(url, data=urlencode(credentials).encode("ascii")),
        "Microsoft Entra authentication",
    )
    return {"Authorization": f"Bearer {response['access_token']}"}


def submit_package(package, version, app_url, headers, published_id):
    if not re.fullmatch(r"[0-9]+", published_id):
        raise ValueError("The Store returned an invalid published submission ID.")
    published = request_store(
        Request(f"{app_url}/submissions/{published_id}", headers=headers),
        "Reading the published submission",
    )
    architecture = "x64"
    previous = [item for item in published["applicationPackages"] if item["architecture"].lower() == architecture]
    if not previous or version <= max(tuple(map(int, item["version"].split("."))) for item in previous):
        raise ValueError("The MSIX version must be newer than the published x64 Store package.")

    bundle = package.with_suffix(".zip")
    upload_name = f"giligili-windows-x64-{'.'.join(map(str, version))}.msix"
    with ZipFile(bundle, "x") as archive:
        archive.write(package, upload_name)

    submissions_url = f"{app_url}/submissions"
    draft = request_store(Request(submissions_url, headers=headers, method="POST"), "Creating a Store submission")
    draft_id = draft["id"]
    if not re.fullmatch(r"[0-9]+", draft_id):
        raise ValueError("The Store returned an invalid draft submission ID.")
    print(f"Created Microsoft Store submission {draft_id}.", flush=True)
    draft_url = f"{submissions_url}/{draft_id}"
    upload_url = draft["fileUploadUrl"]
    storage = urlsplit(upload_url)
    if storage.scheme != "https" or not (storage.hostname or "").endswith(".blob.core.windows.net"):
        raise ValueError("The Store returned an unexpected upload host.")
    for item in draft["applicationPackages"]:
        if item["architecture"].lower() == architecture:
            if version <= tuple(map(int, item["version"].split("."))):
                raise ValueError("The Store x64 package changed while preparing this submission.")
            item["fileStatus"] = "PendingDelete"
    draft["applicationPackages"].append({
        "fileName": upload_name,
        "fileStatus": "PendingUpload",
        "minimumDirectXVersion": "None",
        "minimumSystemRam": "None",
    })
    request_store(
        Request(
            draft_url,
            headers=headers | {"Content-Type": "application/json"},
            data=json.dumps(draft).encode("utf-8"),
            method="PUT",
        ),
        f"Updating Store submission {draft_id}",
    )
    with bundle.open("rb") as stream:
        request_store(
            Request(
                upload_url,
                headers={
                    "Content-Length": str(bundle.stat().st_size),
                    "Content-Type": "application/zip",
                    "x-ms-blob-type": "BlockBlob",
                    "x-ms-version": "2021-12-02",
                },
                data=stream,
                method="PUT",
            ),
            f"Uploading the package for Store submission {draft_id}",
            read_json=False,
            timeout=180,
        )
    commit = request_store(
        Request(f"{draft_url}/commit", headers=headers, method="POST"),
        f"Committing Store submission {draft_id}",
    )
    status = commit["status"]
    if status not in {"CommitStarted", "PreProcessing", "Certification", "PendingPublication", "Publishing", "Published"}:
        raise ValueError(f"Store submission {draft_id} did not enter certification. Check Partner Center.")
    print(f"Microsoft Store accepted submission {draft_id}. Status: {status}.")


def main():
    operation = os.environ["STORE_OPERATION"]
    run_id = os.environ.get("STORE_SOURCE_BUILD_RUN_ID", "")
    run_attempt = os.environ.get("STORE_SOURCE_BUILD_RUN_ATTEMPT", "")
    if operation not in {"check-store", "submit-store"}:
        raise ValueError("Choose check-store or submit-store.")
    if operation == "submit-store" and (os.environ["GITHUB_REF"] != "refs/heads/main" or not run_id):
        raise ValueError("submit-store requires the main branch and a source build run ID.")
    if run_attempt and (not run_id or not re.fullmatch(r"[1-9][0-9]*", run_attempt)):
        raise ValueError("An expected build attempt must be a positive integer with a source build run ID.")

    settings = ("AZURE_AD_TENANT_ID", "AZURE_AD_APPLICATION_CLIENT_ID", "AZURE_AD_APPLICATION_SECRET")
    missing = [name for name in settings if not os.environ.get(name)]
    if missing:
        raise ValueError(f"Missing microsoft-store secrets: {', '.join(missing)}.")

    template = ElementTree.parse(MANIFEST_TEMPLATE).getroot().find(MANIFEST_IDENTITY)
    if template is None:
        raise ValueError("The repository Store manifest lacks a package identity.")
    app_url = f"{STORE_API}/v1.0/my/applications/{PRODUCT_ID}"

    with tempfile.TemporaryDirectory(prefix="giligili-store-") as folder:
        package = Path(folder) / MSIX_NAME
        if run_id:
            version = fetch_build_package(
                os.environ["GITHUB_REPOSITORY"], "main", run_id, package,
                expected_attempt=int(run_attempt) if run_attempt else None,
            )
            verify_manifest(package, template, version)
            print(f"Verified {MSIX_NAME} from run {run_id} with version {'.'.join(map(str, version))}.")

        headers = store_headers()
        app = request_store(Request(app_url, headers=headers), "Reading the GiliGili Store product")
        if (
            app["id"] != PRODUCT_ID
            or app["packageIdentityName"] != template.attrib["Name"]
            or app["publisherName"] != template.attrib["Publisher"]
            or not app.get("lastPublishedApplicationSubmission")
        ):
            raise ValueError("The Store product does not match the published GiliGili package.")

        if app.get("pendingApplicationSubmission"):
            print("GiliGili has a pending Store submission.")
            if operation == "submit-store":
                raise ValueError("Finish the existing Store submission before uploading a new package.")

        if operation == "check-store":
            print(f"Authenticated to Microsoft Store product {PRODUCT_ID} and verified its identity.")
            return

        submit_package(package, version, app_url, headers, app["lastPublishedApplicationSubmission"]["id"])


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError, BadZipFile, ElementTree.ParseError) as error:
        sys.exit(str(error))
