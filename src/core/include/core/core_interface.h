#pragma once

/* NOLINTBEGIN(modernize-deprecated-headers,modernize-use-using) */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
/* NOLINTEND(modernize-deprecated-headers,modernize-use-using) */

// Generic C ABI bridging Core to any host language with a C FFI (Rust, C,
// C#, Swift, ...). This header is valid C (C99 or later) and C++.
//
// Every function is exception-safe: a C++ exception raised while servicing a
// call is caught internally and reported as a failure return instead of
// unwinding across the ABI boundary, which callers on the C side could not
// handle.
//
// CoreSession is opaque on purpose: callers only ever hold a pointer to it,
// created by CoreNew and destroyed by CoreFree.
//
// Every fallible function returns a CoreResult (kCoreOk on success); outputs
// are written through pointer arguments and left untouched on failure.
//
// Several programs may use the same vault at once, each with its own
// session. If another program changes the master password, this session's
// next read or write returns kCoreLocked (writing nothing) and the session
// is locked: unlock it again with the new password (CoreUnlockLocked).
// CORE_API marks the functions exported by the shared library
// (password_manager_core). On Windows, define CORE_USING_SHARED when linking
// against the shared library; nothing is needed to link the static one.
// NOLINTBEGIN(cppcoreguidelines-macro-usage)
#if defined(_WIN32)
#if defined(CORE_BUILDING_SHARED)
#define CORE_API __declspec(dllexport)
#elif defined(CORE_USING_SHARED)
#define CORE_API __declspec(dllimport)
#else
#define CORE_API
#endif
#elif defined(__GNUC__) || defined(__clang__)
#define CORE_API __attribute__((visibility("default")))
#else
#define CORE_API
#endif
// NOLINTEND(cppcoreguidelines-macro-usage)

#ifdef __cplusplus
extern "C" {
#endif

// This header must stay valid C, so it keeps typedef'd structs, C arrays and
// plain enums that C++-only checks would rather see modernized.
// NOLINTBEGIN(modernize-use-using,modernize-avoid-c-arrays,performance-enum-size)

// Capacities, in bytes, so bindings can size their own buffers without
// depending on the C++ headers. core_interface.cc checks that they match
// AccountSize.
enum {
  kCoreDescriptionSize = 128,
  kCoreFieldNameSize = 64,
  kCoreMaxFieldValueSize = 65536
};

// What kind of value an account field holds (see FieldType in
// types/account_fields.h). Every value is a secret whatever its type. A
// field may come back with a type not listed here, written by a newer
// program: show it as text, and keep its type when saving it again.
typedef uint8_t CoreFieldType;
enum {
  kCoreFieldText = 0,
  kCoreFieldEmail = 1,
  kCoreFieldUrl = 2,
  kCoreFieldNote = 3,
  kCoreFieldTotp = 4
};

// Result codes. Same values as CoreStatus in core/core_status.h.
typedef int32_t CoreResult;
enum {
  kCoreOk = 0,
  kCoreNotFound = 1,
  kCoreConflict = 2,
  kCoreBusy = 3,
  kCoreLocked = 4,
  kCoreWrongPassword = 5,
  kCoreInvalidArgument = 6,
  kCoreAlreadyExists = 7,
  kCoreCorrupted = 8,
  kCoreError = 9,
  kCoreBufferTooSmall = 10,
  kCoreUnsupportedVersion = 11
};

typedef struct CoreSession CoreSession;

// An account being written: a description plus any number of fields, built
// up with the CoreDraft* functions and then passed to CoreAddAccount or
// CoreEditAccount. Opaque, like CoreSession: created by CoreDraftNew and
// destroyed by CoreDraftFree. Its contents are wiped when it is cleared or
// freed.
typedef struct CoreAccountDraft CoreAccountDraft;

// Argon2id cost parameters used to derive a new vault's master key:
// memory in KiB (at least 8 per lane), passes and lanes (at least 1 each).
// Each is capped (kCoreMaxKdf*) so that a tampered vault cannot make opening
// it hang or exhaust memory; parameters outside these bounds are rejected.
enum {
  kCoreMinKdfMemoryKibPerLane = 8,
  kCoreMaxKdfMemoryKib = 1048576, /* 1 GiB */
  kCoreMaxKdfIterations = 16,
  kCoreMaxKdfParallelism = 16
};
typedef struct CoreKdfParams {
  uint32_t memory_kib;
  uint32_t iterations;
  uint32_t parallelism;
} CoreKdfParams;

// The parameters CoreCreate uses when given NULL (64 MiB, 3 passes, 4 lanes).
CORE_API CoreKdfParams CoreDefaultKdfParams(void);

// What CoreGetAccount reports about the account it loads; its fields are
// then read one by one with CoreGetAccountField.
typedef struct CoreAccountHeader {
  // Revision the account was read at; pass it back to CoreEditAccount.
  int64_t revision;
  // NUL-padded; not NUL-terminated if it takes the whole array.
  char description[kCoreDescriptionSize];
  size_t field_count;
} CoreAccountHeader;

// A single entry of the account index: the account's stable id (used to
// address it in every call), its position in the list and its decrypted
// description.
typedef struct CoreAccountEntry {
  int64_t id;
  int64_t position;
  int64_t revision;
  char description[kCoreDescriptionSize];
} CoreAccountEntry;

// What CoreGeneratePassword may put in a password (see PasswordOptions in
// core/password_generator.h). `length` is 1 to kCoreMaxGeneratedPasswordLength.
typedef struct CorePasswordOptions {
  size_t length;
  bool numbers;
  bool upper;
  bool lower;
  bool symbols;
  bool exclude_ambiguous;
} CorePasswordOptions;

enum { kCoreMaxGeneratedPasswordLength = 255 };

// Writes a random password plus a terminating NUL into the `out_size` bytes
// at `out`, with at least one character of every enabled class. Needs no
// session. kCoreInvalidArgument (with `out` zeroed when it is not NULL) if
// the options are unusable or `out` is too small.
CORE_API CoreResult CoreGeneratePassword(const CorePasswordOptions* options,
                                         char* out, size_t out_size);

// Hardens the calling process for handling secrets; call it once at
// startup, before unlocking any vault. Linux: no core dumps and no ptrace
// by other processes; macOS: no core dumps; Windows: a working set large
// enough for the memory locked for secrets. kCoreError if any step failed.
// See HardenProcess in core/process_hardening.h.
CORE_API CoreResult CoreHardenProcess(void);

// Stable, human-readable, NUL-terminated name of `result` (e.g. "busy").
// Never returns NULL.
CORE_API const char* CoreResultName(CoreResult result);

// Creates an empty session with no vault open. Returns NULL only if memory
// is exhausted.
CORE_API CoreSession* CoreNew(void);
// Closes any open vault, wipes every secret the session held and frees it.
// `session` may be NULL.
CORE_API void CoreFree(CoreSession* session);

// Master passwords passed to CoreCreate, CoreUnlock and
// CoreChangeMasterPassword are only read during the call and never kept:
// the caller owns those buffers and should wipe them as soon as the call
// returns.
//
// Creates a new vault at `db_path` (a NUL-terminated path) protected by the
// `password_size` bytes at `password` (not necessarily NUL-terminated) and
// leaves it open in `session`. `kdf_params` may be NULL to use
// CoreDefaultKdfParams(). Replaces any vault already open in `session`.
//
// kCoreAlreadyExists if `db_path` already holds a vault; kCoreInvalidArgument
// if the password is empty or the parameters are invalid.
CORE_API CoreResult CoreCreate(CoreSession* session, const char* db_path,
                               const char* password, size_t password_size,
                               const CoreKdfParams* kdf_params);
// Opens the existing vault at `db_path` with the master password. Replaces
// any vault already open in `session`.
//
// kCoreNotFound if there is no vault at `db_path`; kCoreWrongPassword if the
// password does not open it; kCoreUnsupportedVersion if a newer version of
// the program wrote it (ask the user to update).
CORE_API CoreResult CoreUnlock(CoreSession* session, const char* db_path,
                               const char* password, size_t password_size);
// Replaces the master password of the vault open in `session` (see
// Core::ChangeMasterPassword). `kdf_params` may be NULL to keep the vault's
// current parameters. On failure the vault is left exactly as it was.
//
// kCoreWrongPassword if `current_password` is wrong; kCoreInvalidArgument if
// the new password is empty or the parameters are invalid.
CORE_API CoreResult CoreChangeMasterPassword(CoreSession* session,
                                             const char* current_password,
                                             size_t current_password_size,
                                             const char* new_password,
                                             size_t new_password_size,
                                             const CoreKdfParams* kdf_params);
// Closes the vault and wipes the master key and every cached plaintext; the
// session can be reused. `session` may be NULL.
CORE_API void CoreClose(CoreSession* session);
CORE_API bool CoreIsOpen(const CoreSession* session);
// Locks the session: wipes the key and every cached plaintext and closes the
// vault, but remembers which vault it was (see Core::Lock). `session` may be
// NULL.
CORE_API void CoreLock(CoreSession* session);
// Whether `session` is locked on a vault (false for NULL).
CORE_API bool CoreIsLocked(const CoreSession* session);
// Unlocks the vault `session` was locked on with the master password. If it
// fails, the session stays locked. kCoreNotFound if the session remembers
// no vault.
CORE_API CoreResult CoreUnlockLocked(CoreSession* session, const char* password,
                                     size_t password_size);

// Accounts are addressed by their stable id (CoreAccountEntry::id), which
// never changes and is never reused.

// Creates an empty draft. Returns NULL only if memory is exhausted.
CORE_API CoreAccountDraft* CoreDraftNew(void);
// Wipes and frees `draft`. `draft` may be NULL.
CORE_API void CoreDraftFree(CoreAccountDraft* draft);
// Wipes the description and removes every field, so the draft can be reused.
CORE_API void CoreDraftClear(CoreAccountDraft* draft);
// Sets the description to the `description_size` bytes at `description`
// (not necessarily NUL-terminated). kCoreInvalidArgument if it is longer
// than kCoreDescriptionSize.
CORE_API CoreResult CoreDraftSetDescription(CoreAccountDraft* draft,
                                            const char* description,
                                            size_t description_size);
// Appends a field. Neither `name` nor `value` needs to be NUL-terminated,
// and `value` may hold any bytes. kCoreInvalidArgument if the name is longer
// than kCoreFieldNameSize or contains a NUL byte, if the value is longer
// than kCoreMaxFieldValueSize, or if the account would grow past its
// maximum size (1 MiB in total).
CORE_API CoreResult CoreDraftAddField(CoreAccountDraft* draft,
                                      CoreFieldType type, const char* name,
                                      size_t name_size, const char* value,
                                      size_t value_size);

// Encrypts and appends `draft` as a new account and writes its id to
// *out_id unless `out_id` is NULL.
CORE_API CoreResult CoreAddAccount(CoreSession* session,
                                   const CoreAccountDraft* draft,
                                   int64_t* out_id);
// Passed as `expected_revision` to CoreEditAccount to skip the check.
enum { kCoreAnyRevision = -1 };

// Encrypts and overwrites the account `id` with `draft`, provided it is
// still at `expected_revision` (normally the revision CoreGetAccount
// reported). kCoreConflict, with nothing written, if someone else changed it
// in the meantime.
CORE_API CoreResult CoreEditAccount(CoreSession* session, int64_t id,
                                    int64_t expected_revision,
                                    const CoreAccountDraft* draft);
// Deletes the account `id`, shifting later positions down.
CORE_API CoreResult CoreRemoveAccount(CoreSession* session, int64_t id);
// Moves the account `id` to `to_position` (0-based).
CORE_API CoreResult CoreReorderAccount(CoreSession* session, int64_t id,
                                       int64_t to_position);

// Reloads the full account index and writes its entry count to *out_count.
// Individual entries are then read with CoreGetIndexEntry.
CORE_API CoreResult CoreLoadIndex(CoreSession* session, size_t* out_count);
// Copies the `list_index`-th (0-based) loaded index entry into *out_entry.
// kCoreNotFound if `list_index` is out of range.
CORE_API CoreResult CoreGetIndexEntry(const CoreSession* session,
                                      size_t list_index,
                                      CoreAccountEntry* out_entry);
CORE_API void CoreClearIndex(CoreSession* session);
// Finds the loaded index entries whose description contains the
// `query_size` bytes at `query`, ignoring ASCII case (an empty query matches
// everything). Writes the total number of matches to *out_count and the
// first min(*out_count, capacity) matching list indices (as accepted by
// CoreGetIndexEntry) to `out_indices`, which may be NULL if capacity is 0.
CORE_API CoreResult CoreSearchIndex(const CoreSession* session,
                                    const char* query, size_t query_size,
                                    size_t* out_indices, size_t capacity,
                                    size_t* out_count);

// Writes to *out_changed whether another program changed the vault since
// it was unlocked, the index was last loaded or this was last called. When
// it did, the loaded index and account are cleared: call CoreLoadIndex
// again. Cheap enough to poll.
CORE_API CoreResult CoreCheckExternalChanges(CoreSession* session,
                                             bool* out_changed);

// Writes the number of accounts in the vault to *out_count.
CORE_API CoreResult CoreCount(CoreSession* session, size_t* out_count);
// Rebuilds the vault file to reclaim the space of deleted accounts.
CORE_API CoreResult CoreCompact(CoreSession* session);

// Writes every account of the vault open in `session` to a new file at
// `export_path` (NUL-terminated), encrypted so that it opens with the
// vault's current master password (see Core::ExportVault).
// kCoreAlreadyExists if the file already exists.
CORE_API CoreResult CoreExportVault(CoreSession* session,
                                    const char* export_path);
// Adds every account of the export at `export_path` to the end of the vault
// open in `session`, all or nothing. `password` is the master password the
// exported vault had when it was exported. Writes the number of accounts
// added to *out_count unless it is NULL. kCoreWrongPassword if the password
// does not open the file or it was altered; kCoreUnsupportedVersion if a
// newer program exported it; kCoreCorrupted if it is not a valid export.
CORE_API CoreResult CoreImportVault(CoreSession* session,
                                    const char* export_path,
                                    const char* password, size_t password_size,
                                    size_t* out_count);

// Decrypts and loads the account `id`, replacing whatever account was
// previously loaded in this session, and writes its revision, description
// and number of fields to *out_header.
CORE_API CoreResult CoreGetAccount(CoreSession* session, int64_t id,
                                   CoreAccountHeader* out_header);
// Reads the `field_index`-th (0-based) field of the loaded account: its type
// to *out_type, its name (NUL-padded, not NUL-terminated if it takes all
// kCoreFieldNameSize bytes) to `out_name`, and its value (not
// NUL-terminated) to the first *out_value_size bytes of `out_value`.
//
// If `value_capacity` is smaller than the value, only *out_value_size is
// written and kCoreBufferTooSmall is returned: call again with a buffer of
// that size. `out_value` may be NULL if `value_capacity` is 0. kCoreNotFound
// if no account is loaded or `field_index` is out of range.
CORE_API CoreResult CoreGetAccountField(const CoreSession* session,
                                        size_t field_index,
                                        CoreFieldType* out_type,
                                        char out_name[kCoreFieldNameSize],
                                        char* out_value, size_t value_capacity,
                                        size_t* out_value_size);
CORE_API void CoreClearAccount(CoreSession* session);

// NOLINTEND(modernize-use-using,modernize-avoid-c-arrays,performance-enum-size)

#ifdef __cplusplus
}  // extern "C"
#endif
