#include "core/core_interface.h"

#include <algorithm>
#include <array>
#include <cstring>
#include <new>
#include <optional>
#include <span>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

#include "core/core.h"
#include "core/core_status.h"
#include "core/password_generator.h"
#include "core/process_hardening.h"
#include "crypto/crypto.h"
#include "crypto/secure_allocator.h"
#include "types/account_fields.h"
#include "types/account_size.h"

static_assert(kCoreDescriptionSize == AccountSize::kDescription);
static_assert(kCoreFieldNameSize == AccountSize::kFieldName);
static_assert(kCoreMaxFieldValueSize == AccountSize::kMaxFieldValue);
static_assert(std::is_same_v<CoreFieldType, std::underlying_type_t<FieldType>>);
static_assert(kCoreFieldText == static_cast<int>(FieldType::kText));
static_assert(kCoreFieldEmail == static_cast<int>(FieldType::kEmail));
static_assert(kCoreFieldUrl == static_cast<int>(FieldType::kUrl));
static_assert(kCoreFieldNote == static_cast<int>(FieldType::kNote));
static_assert(kCoreFieldTotp == static_cast<int>(FieldType::kTotp));
static_assert(kCoreMaxGeneratedPasswordLength == kMaxGeneratedPasswordLength);
static_assert(kCoreAnyRevision == Core::kAnyRevision);
static_assert(kCoreMinKdfMemoryKibPerLane == Crypto::kMinKdfMemoryKibPerLane);
static_assert(kCoreMaxKdfMemoryKib == Crypto::kMaxKdfParams.memory_kib);
static_assert(kCoreMaxKdfIterations == Crypto::kMaxKdfParams.iterations);
static_assert(kCoreMaxKdfParallelism == Crypto::kMaxKdfParams.parallelism);

// CoreSession simply wraps a Core; it exists so the public header can expose
// an opaque pointer instead of the C++ class definition.
struct CoreSession {
  Core core;
};

// Likewise for an AccountPlain under construction. Drafts are allocated in
// guarded memory (see CoreDraftNew), since they hold plaintext.
struct CoreAccountDraft {
  AccountPlain plain;
};

namespace {

constexpr CoreResult ToResult(CoreStatus status) noexcept {
  return static_cast<CoreResult>(status);
}

// Runs `body` (which returns a CoreStatus), turning any C++ exception into
// kCoreError so it never unwinds across the C ABI.
template <typename Body>
CoreResult Guard(Body&& body) noexcept {
  try {
    return ToResult(std::forward<Body>(body)());
  } catch (...) {
    return kCoreError;
  }
}

std::optional<Crypto::KdfParams> ToKdfParams(
    const CoreKdfParams* params) noexcept {
  if (params == nullptr) {
    return std::nullopt;
  }
  return Crypto::KdfParams{.memory_kib = params->memory_kib,
                           .iterations = params->iterations,
                           .parallelism = params->parallelism};
}

}  // namespace

static_assert(ToResult(CoreStatus::kOk) == kCoreOk);
static_assert(ToResult(CoreStatus::kNotFound) == kCoreNotFound);
static_assert(ToResult(CoreStatus::kConflict) == kCoreConflict);
static_assert(ToResult(CoreStatus::kBusy) == kCoreBusy);
static_assert(ToResult(CoreStatus::kLocked) == kCoreLocked);
static_assert(ToResult(CoreStatus::kWrongPassword) == kCoreWrongPassword);
static_assert(ToResult(CoreStatus::kInvalidArgument) == kCoreInvalidArgument);
static_assert(ToResult(CoreStatus::kAlreadyExists) == kCoreAlreadyExists);
static_assert(ToResult(CoreStatus::kCorrupted) == kCoreCorrupted);
static_assert(ToResult(CoreStatus::kError) == kCoreError);
static_assert(ToResult(CoreStatus::kBufferTooSmall) == kCoreBufferTooSmall);
static_assert(ToResult(CoreStatus::kUnsupportedVersion) ==
              kCoreUnsupportedVersion);

extern "C" {

CoreResult CoreGeneratePassword(const CorePasswordOptions* options, char* out,
                                std::size_t out_size) {
  if (options == nullptr || out == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const PasswordOptions cpp_options{
        .length = options->length,
        .numbers = options->numbers,
        .upper = options->upper,
        .lower = options->lower,
        .symbols = options->symbols,
        .exclude_ambiguous = options->exclude_ambiguous};
    return GeneratePassword(cpp_options, std::span(out, out_size));
  });
}

const char* CoreResultName(CoreResult result) {
  switch (result) {
    case kCoreOk:
    case kCoreNotFound:
    case kCoreConflict:
    case kCoreBusy:
    case kCoreLocked:
    case kCoreWrongPassword:
    case kCoreInvalidArgument:
    case kCoreAlreadyExists:
    case kCoreCorrupted:
    case kCoreError:
    case kCoreBufferTooSmall:
    case kCoreUnsupportedVersion:
      // Every name is a string literal, hence NUL-terminated.
      return ToString(static_cast<CoreStatus>(result)).data();
    default:
      return "unknown";
  }
}

CoreResult CoreHardenProcess(void) {
  return ToResult(HardenProcess());
}

CoreSession* CoreNew(void) {
  return new (std::nothrow) CoreSession();
}

void CoreFree(CoreSession* session) {
  delete session;
}

CoreKdfParams CoreDefaultKdfParams(void) {
  return {.memory_kib = Crypto::kDefaultKdfParams.memory_kib,
          .iterations = Crypto::kDefaultKdfParams.iterations,
          .parallelism = Crypto::kDefaultKdfParams.parallelism};
}

CoreResult CoreCreate(CoreSession* session, const char* db_path,
                      const char* password, std::size_t password_size,
                      const CoreKdfParams* kdf_params) {
  if (session == nullptr || db_path == nullptr || password == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.Create(
        db_path, std::string_view(password, password_size),
        ToKdfParams(kdf_params).value_or(Crypto::kDefaultKdfParams));
  });
}

CoreResult CoreUnlock(CoreSession* session, const char* db_path,
                      const char* password, std::size_t password_size) {
  if (session == nullptr || db_path == nullptr || password == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.Unlock(db_path,
                                std::string_view(password, password_size));
  });
}

CoreResult CoreChangeMasterPassword(CoreSession* session,
                                    const char* current_password,
                                    std::size_t current_password_size,
                                    const char* new_password,
                                    std::size_t new_password_size,
                                    const CoreKdfParams* kdf_params) {
  if (session == nullptr || current_password == nullptr ||
      new_password == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.ChangeMasterPassword(
        std::string_view(current_password, current_password_size),
        std::string_view(new_password, new_password_size),
        ToKdfParams(kdf_params));
  });
}

void CoreClose(CoreSession* session) {
  if (session != nullptr) {
    session->core.Close();
  }
}

bool CoreIsOpen(const CoreSession* session) {
  return session != nullptr && session->core.IsOpen();
}

void CoreLock(CoreSession* session) {
  if (session != nullptr) {
    session->core.Lock();
  }
}

bool CoreIsLocked(const CoreSession* session) {
  return session != nullptr && session->core.IsLocked();
}

CoreResult CoreUnlockLocked(CoreSession* session, const char* password,
                            std::size_t password_size) {
  if (session == nullptr || password == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.UnlockLocked(
        std::string_view(password, password_size));
  });
}

CoreAccountDraft* CoreDraftNew(void) {
  try {
    return MakeSecureUnique<CoreAccountDraft>().release();
  } catch (...) {
    return nullptr;
  }
}

void CoreDraftFree(CoreAccountDraft* draft) {
  SecureDeleter<CoreAccountDraft>{}(draft);
}

void CoreDraftClear(CoreAccountDraft* draft) {
  if (draft != nullptr) {
    draft->plain.SetZero();
  }
}

CoreResult CoreDraftSetDescription(CoreAccountDraft* draft,
                                   const char* description,
                                   std::size_t description_size) {
  if (draft == nullptr || (description == nullptr && description_size > 0)) {
    return kCoreInvalidArgument;
  }
  // A NULL description (with size 0) clears it; "" keeps the pointer valid.
  const std::string_view value =
      description == nullptr ? std::string_view("")
                             : std::string_view(description, description_size);
  return SetAccountField(draft->plain.description, value)
             ? kCoreOk
             : kCoreInvalidArgument;
}

// NOLINTNEXTLINE(bugprone-easily-swappable-parameters): named for callers.
CoreResult CoreDraftAddField(CoreAccountDraft* draft, CoreFieldType type,
                             const char* name, std::size_t name_size,
                             const char* value, std::size_t value_size) {
  if (draft == nullptr || (name == nullptr && name_size > 0) ||
      (value == nullptr && value_size > 0)) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const std::string_view name_view = name == nullptr
                                           ? std::string_view{}
                                           : std::string_view(name, name_size);
    const std::string_view value_view =
        value == nullptr ? std::string_view{}
                         : std::string_view(value, value_size);
    return draft->plain.fields.Append(static_cast<FieldType>(type), name_view,
                                      value_view)
               ? CoreStatus::kOk
               : CoreStatus::kInvalidArgument;
  });
}

CoreResult CoreAddAccount(CoreSession* session, const CoreAccountDraft* draft,
                          std::int64_t* out_id) {
  if (session == nullptr || draft == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] { return session->core.AddAccount(draft->plain, out_id); });
}

CoreResult CoreEditAccount(CoreSession* session, std::int64_t id,
                           std::int64_t expected_revision,
                           const CoreAccountDraft* draft) {
  if (session == nullptr || draft == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.EditAccount(id, expected_revision, draft->plain);
  });
}

CoreResult CoreRemoveAccount(CoreSession* session, std::int64_t id) {
  if (session == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] { return session->core.RemoveAccount(id); });
}

CoreResult CoreReorderAccount(CoreSession* session, std::int64_t id,
                              std::int64_t to_position) {
  if (session == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] { return session->core.ReorderAccount(id, to_position); });
}

CoreResult CoreLoadIndex(CoreSession* session, std::size_t* out_count) {
  if (session == nullptr || out_count == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const CoreStatus status = session->core.LoadIndex();
    if (status == CoreStatus::kOk) {
      *out_count = session->core.Index().size();
    }
    return status;
  });
}

CoreResult CoreGetIndexEntry(const CoreSession* session, std::size_t list_index,
                             CoreAccountEntry* out_entry) {
  if (session == nullptr || out_entry == nullptr) {
    return kCoreInvalidArgument;
  }
  const AccountEntryList& index = session->core.Index();
  if (list_index >= index.size()) {
    return kCoreNotFound;
  }
  const AccountEntry& entry = index[list_index];
  out_entry->id = entry.id;
  out_entry->position = entry.position;
  out_entry->revision = entry.revision;
  std::memcpy(out_entry->description, entry.description.data(),
              entry.description.size());
  return kCoreOk;
}

void CoreClearIndex(CoreSession* session) {
  if (session != nullptr) {
    session->core.ClearIndex();
  }
}

CoreResult CoreSearchIndex(const CoreSession* session, const char* query,
                           std::size_t query_size, std::size_t* out_indices,
                           std::size_t capacity, std::size_t* out_count) {
  if (session == nullptr || out_count == nullptr ||
      (query == nullptr && query_size > 0) ||
      (out_indices == nullptr && capacity > 0)) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const std::vector<std::size_t> matches = session->core.SearchIndex(
        query == nullptr ? std::string_view{}
                         : std::string_view(query, query_size));
    const std::size_t copied = std::min(matches.size(), capacity);
    std::copy_n(matches.begin(), copied, out_indices);
    *out_count = matches.size();
    return CoreStatus::kOk;
  });
}

CoreResult CoreCheckExternalChanges(CoreSession* session, bool* out_changed) {
  if (session == nullptr || out_changed == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const auto changed = session->core.CheckExternalChanges();
    if (!changed.has_value()) {
      return changed.error();
    }
    *out_changed = *changed;
    return CoreStatus::kOk;
  });
}

CoreResult CoreCount(CoreSession* session, std::size_t* out_count) {
  if (session == nullptr || out_count == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const auto count = session->core.Count();
    if (!count.has_value()) {
      return count.error();
    }
    *out_count = *count;
    return CoreStatus::kOk;
  });
}

CoreResult CoreCompact(CoreSession* session) {
  if (session == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] { return session->core.Compact(); });
}

CoreResult CoreExportVault(CoreSession* session, const char* export_path) {
  if (session == nullptr || export_path == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] { return session->core.ExportVault(export_path); });
}

CoreResult CoreImportVault(CoreSession* session, const char* export_path,
                           const char* password, std::size_t password_size,
                           std::size_t* out_count) {
  if (session == nullptr || export_path == nullptr || password == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    return session->core.ImportVault(
        export_path, std::string_view(password, password_size), out_count);
  });
}

CoreResult CoreGetAccount(CoreSession* session, std::int64_t id,
                          CoreAccountHeader* out_header) {
  if (session == nullptr || out_header == nullptr) {
    return kCoreInvalidArgument;
  }
  return Guard([&] {
    const auto account = session->core.GetAccount(id);
    if (!account.has_value()) {
      return account.error();
    }
    const AccountPlain& plain = **account;
    out_header->revision = plain.revision;
    std::memcpy(out_header->description, plain.description.data(),
                plain.description.size());
    out_header->field_count = plain.fields.Size();
    return CoreStatus::kOk;
  });
}

CoreResult CoreGetAccountField(const CoreSession* session,
                               std::size_t field_index, CoreFieldType* out_type,
                               char out_name[kCoreFieldNameSize],
                               char* out_value, std::size_t value_capacity,
                               std::size_t* out_value_size) {
  if (session == nullptr || out_type == nullptr || out_name == nullptr ||
      out_value_size == nullptr ||
      (out_value == nullptr && value_capacity > 0)) {
    return kCoreInvalidArgument;
  }
  const AccountPlain* account = session->core.CurrentAccount();
  if (account == nullptr || field_index >= account->fields.Size()) {
    return kCoreNotFound;
  }

  const FieldView field = account->fields.Get(field_index);
  *out_value_size = field.value.size();
  if (value_capacity < field.value.size()) {
    return kCoreBufferTooSmall;
  }
  *out_type = static_cast<CoreFieldType>(field.type);
  std::memset(out_name, 0, kCoreFieldNameSize);
  if (!field.name.empty()) {
    std::memcpy(out_name, field.name.data(), field.name.size());
  }
  // out_value is non-NULL here unless the value is empty.
  if (out_value != nullptr && !field.value.empty()) {
    std::memcpy(out_value, field.value.data(), field.value.size());
  }
  return kCoreOk;
}

void CoreClearAccount(CoreSession* session) {
  if (session != nullptr) {
    session->core.ClearAccount();
  }
}

}  // extern "C"
