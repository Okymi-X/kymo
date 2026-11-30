import { useQuery } from '@tanstack/react-query'
import { platform } from '../../api/platform'
import { Markdown } from '../Markdown'
import { Button, ErrorText } from '../ui'
import { Modal, ModalBody, ModalFooter, ModalHeader } from '../Modal'
import { Loading } from './bits'

/** The rules text, written in Markdown and shown as safe elements (never raw HTML). */
export function RulesText({ text }: { text: string }) {
  return <Markdown text={text} className="gap-3" />
}

/** The rules of one event, in a dialog on its page. */
export function RulesDialog({ slug, onClose }: { slug: string; onClose: () => void }) {
  const q = useQuery({ queryKey: ['rules', slug], queryFn: () => platform.eventRules(slug) })
  return (
    <Modal label="Rules" onClose={onClose} width="40rem">
      <ModalHeader title={q.data?.title ?? 'Rules'} />
      <ModalBody>
        {q.isPending && <Loading />}
        <ErrorText error={q.error} />
        {q.data && <RulesText text={q.data.body} />}
      </ModalBody>
      <ModalFooter>
        <Button variant="primary" onClick={onClose}>
          Close
        </Button>
      </ModalFooter>
    </Modal>
  )
}
