import json
import os
import re
from http.client import HTTPException
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.parse import quote, urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from . import SCRIPTS, ensure, version_parts, workspace_version
from .github import MSIX_NAME, fetch_msix, positive

PRODUCT_ID = "9NWJWFPPWDZQ"
STORE_API = "https://manage.devcenter.microsoft.com"
PRODUCT_URL = f"{STORE_API}/v1.0/my/applications/{PRODUCT_ID}"
APPX_MANIFEST = "AppxManifest.xml"
IDENTITY = "{http://schemas.microsoft.com/appx/manifest/foundation/windows10}Identity"
TEMPLATE = (SCRIPTS / "windows" / APPX_MANIFEST).read_bytes().decode()


def setting(name):
    value = os.getenv(name)
    ensure(value, f"Missing {name}.")
    return value


def run_number(name):
    value = os.getenv(name)
    if not value:
        return None
    ensure(re.fullmatch("[1-9][0-9]*", value), f"{name} must be a positive integer.")
    ensure(len(value) <= 20 and positive(int(value)), f"Invalid {name}.")
    return int(value)


def msix_version(version):
    major, minor, patch = version_parts(version)
    ensure(major < 65535, "MSIX major version overflow.")
    ensure(max(minor, patch) <= 65535, "Invalid Store package version.")
    return f"{major + 1}.{minor}.{patch}.0"


def parse_version(version):
    invalid = "Invalid Store package version."
    ensure(
        isinstance(version, str) and re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", version),
        invalid,
    )
    fields = tuple(map(int, version.split(".")))
    ensure(max(fields) <= 65535, invalid)
    return fields


class ManifestIdentity(dict):
    @classmethod
    def parse(cls, xml):
        try:
            identities = ET.fromstring(xml).findall(IDENTITY)
        except ET.ParseError:
            raise ValueError("Invalid AppxManifest.xml.") from None
        ensure(identities, "Missing MSIX package identity.")
        ensure(len(identities) == 1, "Duplicate MSIX package identity.")
        return cls(identities[0].attrib)

    def verify_package(self, package, version):
        with ZipFile(package) as archive:
            ensure(
                "AppxSignature.p7x" not in archive.namelist(),
                "The Store package should be unsigned.",
            )
            ensure(
                archive.namelist().count(APPX_MANIFEST) == 1,
                "Invalid AppxManifest.xml.",
            )
            identity = self.parse(archive.read(APPX_MANIFEST).decode())
        ensure(
            identity == self | {"Version": version},
            "MSIX identity, architecture, or version does not match the build.",
        )


def package_manifest(version):
    value = msix_version(version)
    identity = ManifestIdentity.parse(TEMPLATE)
    ensure("Version" in identity, "Missing MSIX version")
    pattern = r"""(<Identity\b[^>]*?\sVersion\s*=\s*["'])[^"']*"""
    xml = re.sub(pattern, lambda match: match[1] + value, TEMPLATE, count=1)
    ensure(
        ManifestIdentity.parse(xml) == identity | {"Version": value},
        "Missing MSIX version",
    )
    return xml


def upload_url(draft):
    raw = draft.get("fileUploadUrl")
    invalid = "Missing or invalid Store upload URL."
    ensure(
        isinstance(raw, str)
        and raw.isascii()
        and not re.search(r"[\x00-\x20\x7f\\]", raw),
        invalid,
    )
    try:
        url = urlsplit(raw)
    except ValueError:
        raise ValueError(invalid) from None
    ensure(
        url.scheme == "https"
        and re.fullmatch(
            r"[a-z0-9][a-z0-9-]*\.blob\.core\.windows\.net(?::443)?", url.netloc.lower()
        )
        and not url.fragment,
        "The Store returned an unexpected upload host.",
    )
    return raw


def verify_resume_target(pending, expected):
    ensure(
        pending == expected,
        "The pending Store submission does not match the requested draft. Run check-store before retrying.",
    )


def verify_unchanged_draft(published, draft):
    ensure(draft.get("status") == "PendingCommit", "The submission is not a draft.")
    upload_url(draft)
    ignored = {"id", "status", "statusDetails", "fileUploadUrl", "friendlyName"}
    for key in sorted((published.keys() | draft.keys()) - ignored):
        if (
            key not in published
            or key not in draft
            or json.dumps(published[key], sort_keys=True)
            != json.dumps(draft[key], sort_keys=True)
        ):
            ensure(re.fullmatch("[a-zA-Z]+", key), "Unexpected Store field.")
            raise ValueError(f"Draft differs from the published submission in {key}.")


def x64_packages(data, invalid):
    packages = data.get("applicationPackages")
    ensure(isinstance(packages, list), invalid)
    for item in packages:
        ensure(
            isinstance(item, dict)
            and all(
                isinstance(item.get(key), str) for key in ("architecture", "version")
            ),
            invalid,
        )
        if item["architecture"].lower() == "x64":
            yield item, parse_version(item["version"])


def update_packages(draft, version, upload_name):
    ensure(
        isinstance(draft.get("applicationPackages"), list),
        "Missing Store draft package list.",
    )
    for item, previous in x64_packages(draft, "Invalid package in the Store draft."):
        ensure(
            parse_version(version) > previous,
            "The Store x64 package changed while preparing this submission.",
        )
        item["fileStatus"] = "PendingDelete"
    draft["applicationPackages"].append(
        {
            "fileName": upload_name,
            "fileStatus": "PendingUpload",
            "minimumDirectXVersion": "None",
            "minimumSystemRam": "None",
        }
    )


def ensure_submission_id(identifier):
    ensure(
        isinstance(identifier, str) and re.fullmatch("[0-9]+", identifier),
        "The Store returned an invalid submission ID.",
    )


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def send(request, operation, timeout=30):
    try:
        with build_opener(NoRedirect()).open(request, timeout=timeout) as response:
            ensure(
                200 <= response.status < 300,
                f"{operation} failed with HTTP {response.status}.",
            )
            return response.read()
    except HTTPError as error:
        error.close()
        raise ValueError(f"{operation} failed with HTTP {error.code}.") from None
    except (OSError, HTTPException, ValueError):
        raise ValueError(f"{operation} could not connect.") from None


def receive_json(request, operation, timeout=30):
    raw = send(request, operation, timeout)
    invalid = f"{operation} returned invalid JSON."
    try:
        data = json.loads(raw)
    except (ValueError, RecursionError):
        raise ValueError(invalid) from None
    ensure(isinstance(data, dict), invalid)
    return data


def authenticate(tenant, client, secret):
    endpoint = (
        f"https://login.microsoftonline.com/{quote(tenant, safe='')}/oauth2/token"
    )
    form = urlencode(
        {
            "grant_type": "client_credentials",
            "client_id": client,
            "client_secret": secret,
            "resource": STORE_API,
        }
    )
    result = receive_json(
        Request(endpoint, data=form.encode()), "Microsoft Entra authentication"
    )
    token = result.get("access_token")
    ensure(
        isinstance(token, str) and token and token.isascii() and token.isprintable(),
        "Microsoft Entra authentication returned invalid JSON.",
    )
    return Store(token)


class Store:
    def __init__(self, token):
        self.token = token

    def request(self, url, method="GET", data=None):
        headers = {"Authorization": "Bearer " + self.token}
        if method == "POST":
            headers["Content-Length"] = "0"
            data = b""
        elif method == "PUT":
            headers["Content-Type"] = "application/json"
            data = json.dumps(data).encode()
        return Request(url, method=method, headers=headers, data=data)

    def submission(self, identifier):
        ensure_submission_id(identifier)
        result = receive_json(
            self.request(f"{PRODUCT_URL}/submissions/{identifier}"),
            "Reading a Store submission",
        )
        ensure(result.get("id") == identifier, "Unexpected Store submission ID.")
        return result

    def submit(self, package, version, published_id, resume):
        submissions = f"{PRODUCT_URL}/submissions"
        previous = self.submission(published_id)
        latest = max(
            (
                v
                for _, v in x64_packages(
                    previous, "Invalid published Store submission."
                )
            ),
            default=None,
        )
        ensure(
            latest and parse_version(version) > latest,
            "The MSIX version must be newer than the published x64 Store package.",
        )
        bundle = package.with_suffix(".zip")
        upload_name = f"giligili-windows-x64-{version}.msix"
        with ZipFile(bundle, "x") as archive:
            archive.write(package, upload_name)
        if resume:
            draft = self.submission(resume)
            verify_unchanged_draft(previous, draft)
        else:
            draft = receive_json(
                self.request(submissions, "POST"), "Creating a Store submission", 180
            )
        identifier = draft.get("id")
        ensure_submission_id(identifier)
        print(f"Preparing Microsoft Store submission {identifier}.")
        draft_url = f"{submissions}/{identifier}"
        upload = upload_url(draft)
        update_packages(draft, version, upload_name)
        receive_json(
            self.request(draft_url, "PUT", draft),
            f"Updating Store submission {identifier}",
        )
        headers = {
            "Content-Type": "application/zip",
            "Content-Length": str(bundle.stat().st_size),
            "x-ms-blob-type": "BlockBlob",
            "x-ms-version": "2021-12-02",
        }
        with bundle.open("rb") as file:
            send(
                Request(upload, method="PUT", data=file, headers=headers),
                f"Uploading the package for Store submission {identifier}",
                180,
            )
        result = receive_json(
            self.request(draft_url + "/commit", "POST"),
            f"Committing Store submission {identifier}",
        )
        status = result.get("status")
        ensure(
            status
            in (
                "CommitStarted",
                "PreProcessing",
                "Certification",
                "PendingPublication",
                "Publishing",
                "Published",
            ),
            f"Store submission {identifier} did not enter certification. Check Partner Center.",
        )
        print(f"Microsoft Store accepted submission {identifier}. Status: {status}.")


def submission_id(app, key):
    item = app.get(key)
    if item is None:
        return None
    ensure(isinstance(item, dict), "Invalid Store submission.")
    identifier = item.get("id")
    ensure_submission_id(identifier)
    return identifier


def run():
    operation = setting("STORE_OPERATION")
    ensure(
        operation in ("check-store", "submit-store"),
        "Choose check-store or submit-store.",
    )
    submit = operation == "submit-store"
    source = run_number("STORE_SOURCE_BUILD_RUN_ID")
    attempt = run_number("STORE_SOURCE_BUILD_RUN_ATTEMPT")
    resume = run_number("STORE_RESUME_SUBMISSION_ID")
    ensure(not resume or submit, "Resuming a draft requires submit-store.")
    ensure(not attempt or source, "An expected attempt requires a source build run ID.")
    if submit:
        ensure(
            os.getenv("GITHUB_REF") == "refs/heads/main" and source,
            "submit-store requires the main branch and a source build run ID.",
        )
    credentials = (
        setting("AZURE_AD_TENANT_ID"),
        setting("AZURE_AD_APPLICATION_CLIENT_ID"),
        setting("AZURE_AD_APPLICATION_SECRET"),
    )
    template = ManifestIdentity.parse(TEMPLATE)
    with TemporaryDirectory(prefix="giligili-store-") as tmp:
        package = Path(tmp) / MSIX_NAME
        if source:
            manifest = fetch_msix(
                setting("GITHUB_REPOSITORY"), "main", source, attempt, package
            )
            version = msix_version(workspace_version(manifest))
            template.verify_package(package, version)
            print(f"Verified {MSIX_NAME} from run {source} with version {version}.")
        store = authenticate(*credentials)
        app = receive_json(
            store.request(PRODUCT_URL), "Reading the GiliGili Store product"
        )
        published = submission_id(app, "lastPublishedApplicationSubmission")
        ensure(published, "No published Store submission.")
        ensure(
            app.get("id") == PRODUCT_ID
            and template["Name"] == app.get("packageIdentityName")
            and template["Publisher"] == app.get("publisherName"),
            "The Store product does not match the published GiliGili package.",
        )
        pending = submission_id(app, "pendingApplicationSubmission")
        if submit:
            verify_resume_target(pending, str(resume) if resume else None)
            return store.submit(package, version, published, pending)
        if pending:
            draft = store.submission(pending)
            status = draft.get("status")
            ensure(
                isinstance(status, str) and re.fullmatch("[A-Za-z]+", status),
                "Invalid Store submission status.",
            )
            print(
                f"Pending Store submission {pending}: {status}. Last published: {published}."
            )
            if status == "PendingCommit":
                previous = store.submission(published)
                try:
                    verify_unchanged_draft(previous, draft)
                except ValueError as error:
                    print(f"Cannot resume this draft: {error}")
                else:
                    print("The draft matches the published submission.")
        print(
            f"Authenticated to Microsoft Store product {PRODUCT_ID} and verified its identity."
        )
