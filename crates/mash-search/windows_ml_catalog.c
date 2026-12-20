/* Read an installed NVIDIA provider through Microsoft's Windows ML catalog.
 * The helper runs in its own process so a catalog error or wait can never
 * take down the ONNX Runtime environment holding Mash's fallback sessions.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <appmodel.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

#pragma comment(lib, "ole32")

/* The public WinMLEpCatalog.h ABI in Microsoft.Windows.AI.MachineLearning.
 * Bind by name so the helper reports a missing catalog as unavailable.
 */
struct WinMLEpCatalog;
struct WinMLEp;
typedef HRESULT (WINAPI *CatalogCreate)(struct WinMLEpCatalog **);
typedef void (WINAPI *CatalogRelease)(struct WinMLEpCatalog *);
typedef HRESULT (WINAPI *FindProvider)(struct WinMLEpCatalog *, const char *,
                                       const char *, struct WinMLEp **);
typedef HRESULT (WINAPI *EnsureReady)(struct WinMLEp *);
typedef HRESULT (WINAPI *GetLibraryPath)(struct WinMLEp *, size_t, char *, size_t *);

static int install_provider(HMODULE module) {
    CatalogCreate create = (CatalogCreate)GetProcAddress(module, "WinMLEpCatalogCreate");
    CatalogRelease release = (CatalogRelease)GetProcAddress(module, "WinMLEpCatalogRelease");
    FindProvider find = (FindProvider)GetProcAddress(module, "WinMLEpCatalogFindProvider");
    EnsureReady ensure = (EnsureReady)GetProcAddress(module, "WinMLEpEnsureReady");
    GetLibraryPath path = (GetLibraryPath)GetProcAddress(module, "WinMLEpGetLibraryPath");
    if (!create || !release || !find || !ensure || !path) {
        return 2;
    }

    struct WinMLEpCatalog *catalog = NULL;
    if (FAILED(create(&catalog)) || !catalog) {
        return 2;
    }
    struct WinMLEp *provider = NULL;
    int result = 2;
    if (SUCCEEDED(find(catalog, "NvTensorRTRTXExecutionProvider", NULL, &provider))
        && provider && SUCCEEDED(ensure(provider))) {
        char library[32768] = {0};
        if (SUCCEEDED(path(provider, sizeof library, library, NULL))
            && library[0] && library[sizeof library - 1] == '\0'
            && fputs(library, stdout) >= 0 && fflush(stdout) == 0) {
            result = 0;
        }
    }
    release(catalog);
    return result;
}

/* The catalog needs EnsureReady in every process before it returns paths.
 * Only the installer should call it. Resolve the catalog's Microsoft Store
 * framework package by family for the current user during offline inference.
 */
static int print_installed_provider(void) {
    const wchar_t family[] = L"Microsoft.WinML.NVIDIA.TRT-RTX.EP.Framework.2_8wekyb3d8bbwe";
    const wchar_t library[] = L"\\ExecutionProvider\\onnxruntime_providers_nv_tensorrt_rtx.dll";
    wchar_t names[4096];
    wchar_t *packages[16];
    UINT32 count = ARRAYSIZE(packages);
    UINT32 name_length = ARRAYSIZE(names);
    if (GetPackagesByPackageFamily(family, &count, packages, &name_length, names)
        != ERROR_SUCCESS) {
        return 0;
    }

    for (UINT32 i = 0; i < count; ++i) {
        wchar_t file[32768] = {0};
        UINT32 length = ARRAYSIZE(file);
        if (GetPackagePathByFullName(packages[i], &length, file) != ERROR_SUCCESS
            || length == 0 || length - 1 + ARRAYSIZE(library) > ARRAYSIZE(file)) {
            continue;
        }
        memcpy(file + length - 1, library, sizeof library);
        DWORD attributes = GetFileAttributesW(file);
        if (attributes == INVALID_FILE_ATTRIBUTES || (attributes & FILE_ATTRIBUTE_DIRECTORY)) {
            continue;
        }
        char path[32768];
        if (WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, file, -1,
                                path, sizeof path, NULL, NULL) > 0) {
            return fputs(path, stdout) >= 0 && fflush(stdout) == 0 ? 0 : 2;
        }
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "ready") && strcmp(argv[1], "install"))) {
        return 1;
    }
    if (strcmp(argv[1], "ready") == 0) {
        return print_installed_provider();
    }
    wchar_t file[32768];
    DWORD length = GetModuleFileNameW(NULL, file, ARRAYSIZE(file));
    if (length == 0 || length >= ARRAYSIZE(file)) {
        return 2;
    }
    wchar_t *slash = wcsrchr(file, L'\\');
    const wchar_t dll[] = L"Microsoft.Windows.AI.MachineLearning.dll";
    if (!slash || (size_t)(slash + 1 - file) + ARRAYSIZE(dll) > ARRAYSIZE(file)) {
        return 2;
    }
    memcpy(slash + 1, dll, sizeof dll);
    if (!SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_APPLICATION_DIR
                                  | LOAD_LIBRARY_SEARCH_SYSTEM32)) {
        return 2;
    }
    HRESULT initialized = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(initialized)) {
        return 2;
    }
    HMODULE module = LoadLibraryExW(file, NULL, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
                                               | LOAD_LIBRARY_SEARCH_SYSTEM32);
    int result = 2;
    if (module) {
        result = install_provider(module);
        FreeLibrary(module);
    }
    CoUninitialize();
    return result;
}
