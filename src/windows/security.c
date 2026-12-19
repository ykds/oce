#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <aclapi.h>
#include <sddl.h>
#include <stdbool.h>
#include <stdio.h>
#include <wchar.h>

// The caller owns the buffer. TOKEN_USER contains a pointer into that buffer.
typedef union {
    TOKEN_USER user;
    BYTE bytes[sizeof(TOKEN_USER) + SECURITY_MAX_SID_SIZE];
} Identity;

static PSID user_sid(HANDLE process, Identity *id) {
    HANDLE token;
    DWORD size;
    if (!OpenProcessToken(process, TOKEN_QUERY, &token)) return NULL;
    BOOL ok = GetTokenInformation(token, TokenUser, id, sizeof(*id), &size);
    CloseHandle(token);
    return ok ? id->user.User.Sid : NULL;
}

bool oce_sid(WCHAR *dest, size_t capacity) {
    Identity id;
    WCHAR *sid;
    PSID user = user_sid(GetCurrentProcess(), &id);
    if (!user || !ConvertSidToStringSidW(user, &sid)) return false;
    bool ok = wcscpy_s(dest, capacity, sid) == 0;
    LocalFree(sid);
    return ok;
}

static bool private_attributes(SECURITY_ATTRIBUTES *sa) {
    WCHAR sid[192], rule[256];
    if (!oce_sid(sid, 192)) return false;
    // Specify the owner even when the process has an elevated token.
    if (swprintf_s(rule, 256, L"O:%lsD:P(A;OICI;FA;;;%ls)", sid, sid) < 0) return false;
    sa->nLength = sizeof(*sa);
    sa->bInheritHandle = FALSE;
    return ConvertStringSecurityDescriptorToSecurityDescriptorW(
        rule, SDDL_REVISION_1, &sa->lpSecurityDescriptor, NULL) != 0;
}

SECURITY_ATTRIBUTES *oce_attributes(void) {
    SECURITY_ATTRIBUTES *sa = LocalAlloc(LPTR, sizeof(*sa));
    if (sa && private_attributes(sa)) return sa;
    LocalFree(sa);
    return NULL;
}

void oce_release(SECURITY_ATTRIBUTES *sa) {
    LocalFree(sa->lpSecurityDescriptor);
    LocalFree(sa);
}

bool oce_verify(HANDLE file) {
    BY_HANDLE_FILE_INFORMATION info;
    if (!GetFileInformationByHandle(file, &info) ||
        (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
    Identity id;
    PSID user = user_sid(GetCurrentProcess(), &id), owner;
    PACL acl;
    PSECURITY_DESCRIPTOR sd;
    if (!user || GetSecurityInfo(file, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION |
            DACL_SECURITY_INFORMATION, &owner, NULL, &acl, NULL, &sd) != ERROR_SUCCESS) return false;
    ACCESS_ALLOWED_ACE *ace;
    bool ok = owner && EqualSid(owner, user) && acl && acl->AceCount == 1 &&
        GetAce(acl, 0, (void **)&ace) && ace->Header.AceType == ACCESS_ALLOWED_ACE_TYPE &&
        EqualSid(&ace->SidStart, user);
    if (ok && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) {
        const BYTE inherit = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
        ok = (ace->Header.AceFlags & inherit) == inherit &&
            !(ace->Header.AceFlags & (INHERIT_ONLY_ACE | NO_PROPAGATE_INHERIT_ACE));
    }
    LocalFree(sd);
    return ok;
}

bool oce_private_dir(const WCHAR *path) {
    SECURITY_ATTRIBUTES sa;
    if (!private_attributes(&sa)) return false;
    BOOL created = CreateDirectoryW(path, &sa);
    DWORD error = GetLastError();
    LocalFree(sa.lpSecurityDescriptor);
    if (!created && error != ERROR_ALREADY_EXISTS) return false;
    HANDLE dir = CreateFileW(path, READ_CONTROL | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (dir == INVALID_HANDLE_VALUE) return false;
    BY_HANDLE_FILE_INFORMATION info;
    bool ok = GetFileInformationByHandle(dir, &info) &&
        (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && oce_verify(dir);
    CloseHandle(dir);
    return ok;
}

bool oce_server_is_user(HANDLE pipe) {
    ULONG pid;
    if (!GetNamedPipeServerProcessId(pipe, &pid)) return false;
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!process) return false;
    Identity a, b;
    PSID user = user_sid(GetCurrentProcess(), &a), server = user_sid(process, &b);
    bool ok = user && server && EqualSid(user, server);
    CloseHandle(process);
    return ok;
}
