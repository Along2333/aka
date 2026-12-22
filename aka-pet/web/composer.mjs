export function submitOnReturn(event) {
  if (event.isComposing || event.shiftKey || event.key !== 'Enter') return;
  event.preventDefault();
  event.currentTarget.form.requestSubmit();
}
