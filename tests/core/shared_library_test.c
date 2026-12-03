/*
 * Uses the shared core library the way a host in another language would:
 * C only, linked against password_manager_core and nothing else. A function
 * missing from the library's exports fails the link.
 */
#include <stdio.h>
#include <string.h>

#include "core/core_interface.h"

#define CHECK(condition)                                              \
  do {                                                                \
    if (!(condition)) {                                               \
      fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition); \
      return 1;                                                       \
    }                                                                 \
  } while (0)

static const char kVault[] = "shared_library_test.sqlite3";
static const char kExport[] = "shared_library_test.pmvault";
static const char kPassword[] = "shared library";

static int Run(CoreSession* session) {
  const CoreKdfParams kdf = {8, 1, 1};
  CoreAccountDraft* draft = NULL;
  size_t count = 0;
  CoreAccountEntry entry;
  CoreAccountHeader header;

  CHECK(CoreCreate(session, kVault, kPassword, strlen(kPassword), &kdf) ==
        kCoreOk);
  draft = CoreDraftNew();
  CHECK(draft != NULL);
  CHECK(CoreDraftSetDescription(draft, "site", 4) == kCoreOk);
  CHECK(CoreDraftAddField(draft, kCoreFieldText, "Password", 8, "pw", 2) ==
        kCoreOk);
  CHECK(CoreAddAccount(session, draft, NULL) == kCoreOk);
  CoreDraftFree(draft);

  CHECK(CoreLoadIndex(session, &count) == kCoreOk && count == 1);
  CHECK(CoreGetIndexEntry(session, 0, &entry) == kCoreOk);
  CHECK(strcmp(entry.description, "site") == 0);
  CHECK(CoreGetAccount(session, entry.id, &header) == kCoreOk);
  CHECK(header.field_count == 1);

  CHECK(CoreExportVault(session, kExport) == kCoreOk);
  CoreLock(session);
  CHECK(CoreIsLocked(session));
  CHECK(CoreUnlockLocked(session, kPassword, strlen(kPassword)) == kCoreOk);
  CHECK(CoreImportVault(session, kExport, kPassword, strlen(kPassword),
                        &count) == kCoreOk &&
        count == 1);
  CHECK(CoreCount(session, &count) == kCoreOk && count == 2);
  CHECK(strcmp(CoreResultName(kCoreUnsupportedVersion),
               "unsupported version") == 0);
  return 0;
}

int main(void) {
  CoreSession* session = NULL;
  int result = 0;

  remove(kVault);
  remove(kExport);
  session = CoreNew();
  if (session == NULL) {
    return 1;
  }
  result = Run(session);
  CoreFree(session);
  remove(kVault);
  remove(kExport);
  return result;
}
