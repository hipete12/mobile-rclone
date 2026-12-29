package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.rclone.BackendSchema
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.ValidationResult
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.PrimaryButton
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.StatusBadge
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import kotlinx.coroutines.launch

/** Outcome of the last tap on "Validate"; `null` once the settings have changed again. */
private enum class CheckResult { VALID, FAILED }

/** Form for a new remote, or for the settings of [existingName]. */
@Composable
internal fun RemoteFormDialog(
    existingName: String?,
    existingConfig: Map<String, String>,
    templates: List<BackendTemplate>,
    controller: MainController,
    onDismiss: () -> Unit,
    onSave: (name: String, type: String, params: Map<String, String>, obscureKeys: List<String>) -> Unit
) {
    val scope = rememberCoroutineScope()
    var name by remember { mutableStateOf(existingName.orEmpty()) }
    var selectedType by remember { mutableStateOf(existingConfig["type"] ?: templates.firstOrNull()?.type ?: "s3") }
    val template = templates.firstOrNull { it.type == selectedType }

    // All configured key -> value entries for this remote (both primary and added options).
    var valuesMap by remember(selectedType, existingConfig) {
        val init = linkedMapOf<String, String>()
        template?.fields?.forEach { spec ->
            val v = existingConfig[spec.key] ?: spec.defaultValue
            if (v.isNotEmpty()) init[spec.key] = v
        }
        existingConfig.forEach { (k, v) ->
            if (k != "type" && v.isNotEmpty()) init[k] = v
        }
        mutableStateOf(init)
    }

    // Track additional option keys explicitly added by the user (or present in existingConfig outside primary fields).
    val primaryTemplateKeys = remember(selectedType, template) {
        template?.fields?.map { it.key }?.toSet().orEmpty()
    }
    val addedExtraKeys = remember(selectedType, existingConfig) {
        mutableStateListOf<String>().apply {
            existingConfig.keys
                .filter { it != "type" && it !in primaryTemplateKeys }
                .sorted()
                .forEach { add(it) }
        }
    }

    // Live rclone fs.Registry schema for (selectedType, activeProvider).
    var schema by remember { mutableStateOf<BackendSchema?>(null) }
    var isLoadingSchema by remember { mutableStateOf(false) }
    var validation by remember { mutableStateOf<ValidationResult?>(null) }
    var checkResult by remember { mutableStateOf<CheckResult?>(null) }
    var showAddOptionPicker by remember { mutableStateOf(false) }

    val activeProvider = remember(schema?.providerKey, valuesMap, selectedType) {
        val pKey = schema?.providerKey?.takeIf { it.isNotBlank() }
            ?: when (selectedType) {
                "s3" -> "provider"
                "webdav" -> "vendor"
                else -> ""
            }
        if (pKey.isNotEmpty()) valuesMap[pKey].orEmpty() else ""
    }

    LaunchedEffect(selectedType, activeProvider) {
        if (selectedType.isBlank()) {
            schema = null
            return@LaunchedEffect
        }
        isLoadingSchema = true
        schema = runCatching { controller.backend.backendOptions(selectedType, activeProvider) }.getOrNull()
        isLoadingSchema = false
    }

    LaunchedEffect(selectedType, valuesMap) {
        checkResult = null
        if (selectedType.isBlank()) {
            validation = null
            return@LaunchedEffect
        }
        validation = runCatching { controller.backend.validateRemote(selectedType, valuesMap) }.getOrNull()
    }

    val specByName = remember(schema) {
        schema?.allOptions?.associateBy { it.name }.orEmpty()
    }

    // Primary keys: either template fields or the backend's top basic options if it's a custom/untemplated backend.
    val primaryKeys = remember(selectedType, template, schema) {
        if (template != null && template.fields.isNotEmpty()) {
            template.fields.map { it.key }
        } else {
            schema?.basicOptions?.take(8)?.map { it.name }.orEmpty()
        }
    }

    fun setValue(key: String, value: String) {
        valuesMap = LinkedHashMap(valuesMap).apply {
            if (value.isEmpty()) remove(key) else put(key, value)
        }
    }

    val typeText = typeName(selectedType) + if (activeProvider.isNotBlank()) ", $activeProvider" else ""
    val nameError = if (existingName == null && name.isNotBlank() && !RcloneConfigHelper.isValidRemoteName(name)) {
        "Use letters, digits, dots, dashes and underscores, and start with a letter or digit."
    } else {
        null
    }
    val fieldErrors = validation?.fieldErrors.orEmpty()

    FullScreenDialog(
        title = if (existingName == null) "Add remote" else "Edit remote",
        subtitle = existingName,
        onDismissRequest = onDismiss,
        footer = {
            FormFooter(
                problems = listOfNotNull("Name".takeIf { nameError != null }) + fieldErrors.keys.map(::optionLabel),
                invalid = nameError != null || validation?.valid == false,
                checkResult = checkResult,
                saveEnabled = name.isNotBlank() && nameError == null && selectedType.isNotBlank() && validation?.valid != false,
                onCancel = onDismiss,
                onValidate = {
                    scope.launch {
                        val result = runCatching { controller.backend.validateRemote(selectedType, valuesMap) }.getOrNull()
                        if (result != null) validation = result
                        checkResult = when {
                            result == null -> CheckResult.FAILED
                            result.valid -> CheckResult.VALID
                            else -> null
                        }
                    }
                },
                onSave = {
                    val merged = linkedMapOf<String, String>()
                    valuesMap.forEach { (k, v) ->
                        if (k.isNotBlank() && v.isNotBlank()) merged[k.trim()] = v.trim()
                    }
                    val obscureKeys = buildList {
                        template?.fields?.filter { it.obscure }?.forEach { add(it.key) }
                        schema?.allOptions?.filter { it.isPassword }?.forEach { add(it.name) }
                    }.distinct()
                    onSave(name.trim(), selectedType.trim(), merged, obscureKeys)
                }
            )
        }
    ) {
        if (existingName == null) {
            FormField(
                label = "Name",
                value = name,
                onValueChange = { name = it },
                placeholder = "For example minio-lab",
                help = "Letters, digits, dots, dashes and underscores.",
                error = nameError
            )
        } else {
            FormField(
                label = "Name",
                value = name,
                onValueChange = {},
                enabled = false,
                help = "The name can't be changed after a remote was added."
            )
        }

        SelectField(
            label = "Type",
            value = template,
            options = templates,
            onSelect = { selectedType = it.type },
            optionLabel = { it.displayName },
            optionDetail = { "${sentenceCase(it.category)} · ${it.type}" },
            valueText = typeName(selectedType),
            help = if (isLoadingSchema) {
                "Loading the settings of this type…"
            } else {
                schema?.description?.let { shorten(firstParagraph(it)) }?.takeIf { it != typeName(selectedType) }
            }
        )

        if (template?.supportsOAuth == true) {
            FieldFrame("Account", help = "If you have your own OAuth client ID, enter it below first.") {
                TonalButton(
                    text = "Sign in with the browser",
                    icon = Icons.AutoMirrored.Outlined.OpenInNew,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        val (endpoint, scopeStr) = when (selectedType) {
                            "drive" -> "https://accounts.google.com/o/oauth2/auth" to "https://www.googleapis.com/auth/drive"
                            "onedrive" -> "https://login.microsoftonline.com/common/oauth2/v2.0/authorize" to "Files.ReadWrite.All offline_access"
                            "dropbox" -> "https://www.dropbox.com/oauth2/authorize" to ""
                            else -> "" to ""
                        }
                        val cid = valuesMap["client_id"].orEmpty().ifBlank { "mobile-rclone-client" }
                        if (endpoint.isNotBlank()) {
                            controller.startOAuthFlow(
                                provider = selectedType,
                                authEndpoint = endpoint,
                                clientId = cid,
                                scopeStr = scopeStr,
                                extraParams = mapOf("access_type" to "offline", "prompt" to "consent")
                            ) { code ->
                                valuesMap = LinkedHashMap(valuesMap).apply {
                                    put("token", "{\"auth_code\":\"$code\"}")
                                }
                            }
                        }
                    }
                )
            }
        }

        // Primary fields with live rclone schema choices, switches and help
        primaryKeys.forEach { key ->
            val templateSpec = template?.fields?.firstOrNull { it.key == key }
            OptionField(
                spec = specByName[key] ?: BackendOptionSpec(
                    name = key,
                    default = templateSpec?.defaultValue.orEmpty(),
                    required = templateSpec?.required ?: false,
                    isPassword = templateSpec?.obscure ?: false,
                    sensitive = templateSpec?.secret ?: false
                ),
                value = valuesMap[key].orEmpty(),
                onValueChange = { setValue(key, it) },
                placeholder = templateSpec?.placeholder.orEmpty(),
                error = fieldErrors[key]
            )
        }

        HorizontalDivider()

        val availableCount = schema?.allOptions?.count { it.name !in primaryKeys && it.name !in addedExtraKeys } ?: 0
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("More options", style = MaterialTheme.typography.titleSmall)
                Text(
                    "$availableCount available for this type",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Spacer(Modifier.width(12.dp))
            TonalButton("Add option", { showAddOptionPicker = true }, icon = Icons.Outlined.Add)
        }

        // rclone's warnings about an option stand at its field, the others below the form.
        val warnings = validation?.warnings.orEmpty()
        val unknownKeys = validation?.unknownKeys.orEmpty()
        fun warningsFor(key: String) = warnings.filter { it.contains("\"$key\"") || it.startsWith("$key ") }
        val shownAtField = addedExtraKeys.flatMap(::warningsFor).toSet()

        addedExtraKeys.forEach { key ->
            val isUnknown = key in unknownKeys
            OptionField(
                spec = specByName[key] ?: BackendOptionSpec(name = key, help = if (isUnknown) "" else "Custom option"),
                value = valuesMap[key].orEmpty(),
                onValueChange = { setValue(key, it) },
                error = fieldErrors[key],
                warning = warningsFor(key).joinToString("\n").ifEmpty {
                    if (isUnknown) "rclone doesn't know this option for ${typeName(selectedType)}." else ""
                },
                onRemove = {
                    addedExtraKeys.remove(key)
                    setValue(key, "")
                }
            )
        }

        fieldErrors.filterKeys { it !in primaryKeys && it !in addedExtraKeys }.forEach { (key, message) ->
            Note("${optionLabel(key)} ($key): $message", Tone.DANGER)
        }
        warnings.filterNot { it in shownAtField }.take(3).forEach { Note(it, Tone.WARN) }
    }

    if (showAddOptionPicker) {
        val availableOptions = remember(schema, primaryKeys, addedExtraKeys.toList()) {
            val used = primaryKeys.toSet() + addedExtraKeys.toSet()
            schema?.allOptions?.filter { it.name !in used }.orEmpty()
        }
        OptionPickerDialog(
            typeText = typeText,
            options = availableOptions,
            onDismiss = { showAddOptionPicker = false },
            onSelectOption = { opt ->
                showAddOptionPicker = false
                if (opt.name !in addedExtraKeys && opt.name !in primaryKeys) {
                    addedExtraKeys.add(opt.name)
                    if (opt.default.isNotBlank() && !valuesMap.containsKey(opt.name)) {
                        setValue(opt.name, opt.default)
                    }
                }
            },
            onAddCustomKey = { customKey ->
                val clean = customKey.trim()
                showAddOptionPicker = false
                if (clean.isNotEmpty() && clean !in addedExtraKeys && clean !in primaryKeys) {
                    addedExtraKeys.add(clean)
                }
            }
        )
    }
}

/** The buttons, and above them what the check of the settings found: the field may be scrolled out of view. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FormFooter(
    problems: List<String>,
    invalid: Boolean,
    checkResult: CheckResult?,
    saveEnabled: Boolean,
    onCancel: () -> Unit,
    onValidate: () -> Unit,
    onSave: () -> Unit
) {
    Column(Modifier.fillMaxWidth()) {
        val badge = Modifier.padding(top = 4.dp, bottom = 4.dp)
        when {
            invalid -> {
                val count = if (problems.size <= 1) "1 problem" else "${problems.size} problems"
                val text = if (problems.isEmpty()) count else "$count: ${problems.joinToString()}"
                StatusBadge(text, Tone.DANGER, badge, Icons.Outlined.ErrorOutline)
            }
            checkResult == CheckResult.VALID -> StatusBadge("Settings are valid", Tone.SECURE, badge, Icons.Outlined.CheckCircle)
            checkResult == CheckResult.FAILED -> StatusBadge("The settings couldn't be checked", Tone.WARN, badge, Icons.Outlined.Info)
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            GhostButton("Cancel", onCancel)
            TonalButton("Validate", onValidate)
            PrimaryButton("Save", onSave, enabled = saveEnabled)
        }
    }
}
