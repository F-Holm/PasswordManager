/*
 * Compiled as C (see tests/core/CMakeLists.txt) to prove that
 * core/core_interface.h is a valid C header, not just C++ with extern "C".
 */
#include "core/core_interface.h"

#include <string.h>

int CoreCHeaderSmokeTest(void);

int CoreCHeaderSmokeTest(void) {
  /* Sizes are compile-time constants usable for C array bounds. */
  char description[kCoreDescriptionSize];
  char name[kCoreFieldNameSize];
  CoreAccountHeader header;
  CoreAccountEntry entry;
  CoreKdfParams params;
  CoreFieldType type = kCoreFieldText;
  size_t value_size = 0;

  memset(description, 0, sizeof description);
  memset(name, 0, sizeof name);
  memset(&header, 0, sizeof header);
  memset(&entry, 0, sizeof entry);
  params = CoreDefaultKdfParams();

  if (sizeof header.description != sizeof description) {
    return 1;
  }
  /* Null arguments must fail safely from C as well. */
  if (CoreCreate(NULL, "vault", "pw", 2, &params) != kCoreInvalidArgument) {
    return 2;
  }
  if (CoreUnlock(NULL, "vault", "pw", 2) != kCoreInvalidArgument) {
    return 6;
  }
  if (CoreIsOpen(NULL)) {
    return 3;
  }
  if (CoreAddAccount(NULL, NULL, NULL) != kCoreInvalidArgument) {
    return 4;
  }
  if (CoreGetAccountField(NULL, 0, &type, name, NULL, 0, &value_size) !=
      kCoreInvalidArgument) {
    return 7;
  }
  if (CoreDraftAddField(NULL, kCoreFieldNote, "n", 1, "v", 1) !=
      kCoreInvalidArgument) {
    return 8;
  }
  CoreDraftFree(NULL);
  if (CoreResultName(kCoreOk) == NULL) {
    return 5;
  }
  CoreClose(NULL);
  CoreFree(NULL);
  return 0;
}
